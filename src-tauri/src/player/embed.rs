//! Video inside the app window.
//!
//! Linux (GTK3 + WebKitGTK): at startup the webview is moved into a
//! `gtk::Overlay` above a `gtk::GLArea` and made transparent. During
//! embedded playback mpv draws into the GLArea through libmpv's render API
//! (the layering used by miteiru and stremio-accru; the GL wiring follows
//! mpv-examples' GTK render example), while the page above it goes
//! see-through and draws the player controls (`PlayerOverlay.svelte`).
//! Keys still go to mpv, so its shortcuts work as in the separate window.
//! The GLArea only exists on screen while something plays.
//!
//! Other platforms: not yet (`available()` is false, the separate mpv
//! window is used).

use std::sync::Arc;

use super::libmpv::Mpv;
use crate::error::Result;

#[cfg(target_os = "linux")]
pub use linux::{attach, available, detach, emit, install, set_fullscreen};

#[cfg(not(target_os = "linux"))]
mod other {
    use super::*;
    pub fn available() -> bool {
        false
    }
    pub async fn attach(_mpv: Arc<Mpv>) -> Result<()> {
        Err(crate::error::AppError::Player("embedded playback isn't supported on this platform".into()))
    }
    pub async fn detach() {}
    pub fn set_fullscreen(_on: bool) {}
    pub fn emit(_event: &str, _payload: serde_json::Value) {}
}
#[cfg(not(target_os = "linux"))]
pub use other::{attach, available, detach, emit, set_fullscreen};

#[cfg(target_os = "linux")]
mod linux {
    use std::cell::RefCell;
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};

    use gtk::prelude::*;
    use libloading::Library;
    use tauri::{Emitter, Manager};

    use super::*;
    use crate::error::AppError;
    use crate::player::libmpv::{self, Render};

    /// The GLArea and, while playing, mpv's renderer. GTK main thread only.
    struct View {
        area: gtk::GLArea,
        render: RefCell<Option<Render>>,
    }

    thread_local! {
        static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    }

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

    /// Embedded playback can be used: the window was set up and libmpv loads.
    pub fn available() -> bool {
        INSTALLED.load(Ordering::SeqCst) && libmpv::api().is_ok()
    }

    /// Put the webview over a GLArea. Call once, on the main thread, after
    /// the main window exists.
    pub fn install(window: &tauri::WebviewWindow) -> Result<()> {
        let err = |e: &dyn std::fmt::Display| AppError::Player(format!("embedded video setup: {e}"));
        let vbox = window.default_vbox().map_err(|e| err(&e))?;
        let web = vbox.children().last().cloned().ok_or_else(|| err(&"no webview in the window"))?;

        let area = gtk::GLArea::new();
        area.set_auto_render(false);
        area.set_has_depth_buffer(false);
        area.set_has_stencil_buffer(false);
        area.connect_render(|area, _| {
            draw(area);
            gtk::glib::Propagation::Stop
        });

        let overlay = gtk::Overlay::new();
        vbox.remove(&web);
        overlay.add(&area);
        overlay.add_overlay(&web);
        vbox.pack_start(&overlay, true, true, 0);
        overlay.show_all();
        area.hide();

        // The page decides what's opaque (its CSS background), so the video
        // shows through only where the player view is transparent.
        window
            .with_webview(|w| {
                use webkit2gtk::WebViewExt;
                w.inner().set_background_color(&gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
            })
            .map_err(|e| err(&e))?;

        VIEW.with(|v| *v.borrow_mut() = Some(View { area, render: RefCell::new(None) }));
        let _ = APP.set(window.app_handle().clone());
        INSTALLED.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Run `f` on the GTK main thread and wait for its result.
    async fn on_main<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        gtk::glib::MainContext::default().invoke(move || {
            let _ = tx.send(f());
        });
        rx.await.map_err(|_| AppError::Player("GTK main loop is gone".into()))
    }

    /// Show the video surface and start drawing `mpv` into it.
    pub async fn attach(mpv: Arc<Mpv>) -> Result<()> {
        on_main(move || attach_main(mpv)).await??;
        if let Some(app) = APP.get() {
            let _ = app.emit("embedded-player", true);
        }
        Ok(())
    }

    fn attach_main(mpv: Arc<Mpv>) -> Result<()> {
        VIEW.with(|v| {
            let v = v.borrow();
            let view = v.as_ref().ok_or_else(|| AppError::Player("embedded video isn't set up".into()))?;
            if view.render.borrow().is_some() {
                return Ok(()); // already attached (next episode)
            }
            view.area.show();
            view.area.realize();
            view.area.make_current();
            if let Some(e) = view.area.error() {
                view.area.hide();
                return Err(AppError::Player(format!("no OpenGL for embedded video: {e}")));
            }
            // SAFETY: the GLArea's context is current; get_proc_address
            // resolves functions for the same GL/EGL implementation.
            let mut render = unsafe { Render::new(mpv, get_proc_address, gl().display) }?;
            render.on_update(Box::new(|| {
                gtk::glib::MainContext::default().invoke(|| {
                    VIEW.with(|v| {
                        if let Some(view) = v.borrow().as_ref() {
                            view.area.queue_render();
                        }
                    })
                });
            }));
            *view.render.borrow_mut() = Some(render);
            view.area.queue_render();
            Ok(())
        })
    }

    /// Stop drawing, free the renderer (before mpv is destroyed) and hide
    /// the video surface.
    pub async fn detach() {
        let _ = on_main(|| {
            VIEW.with(|v| {
                if let Some(view) = v.borrow().as_ref() {
                    if view.render.borrow().is_some() {
                        view.area.make_current();
                        view.render.borrow_mut().take(); // frees with the context current
                    }
                    view.area.hide();
                }
            })
        })
        .await;
        if let Some(app) = APP.get() {
            let _ = app.emit("embedded-player", false);
        }
    }

    /// Tell the page drawing the player controls.
    pub fn emit(event: &str, payload: serde_json::Value) {
        if let Some(app) = APP.get() {
            let _ = app.emit(event, payload);
        }
    }

    /// mpv's fullscreen property (f key, OSC button) drives the app window.
    pub fn set_fullscreen(on: bool) {
        if let Some(w) = APP.get().and_then(|a| a.get_webview_window("main")) {
            let _ = w.set_fullscreen(on);
        }
    }

    /// GLArea "render": let mpv draw into the area's framebuffer.
    fn draw(area: &gtk::GLArea) {
        VIEW.with(|v| {
            let v = v.borrow();
            let Some(render) = v.as_ref().and_then(|view| view.render.try_borrow().ok()) else { return };
            let Some(render) = render.as_ref() else { return };
            let scale = area.scale_factor();
            let (w, h) = (area.allocated_width() * scale, area.allocated_height() * scale);
            let mut fbo: c_int = 0;
            if let Some(get) = gl().get_integerv {
                // SAFETY: context is current inside the render signal.
                unsafe { get(GL_FRAMEBUFFER_BINDING, &mut fbo) };
            }
            render.wants_frame(); // acknowledges the update (advanced control)
            render.draw(fbo, w, h, true);
        });
    }

    // ---------- OpenGL function loading ----------

    const GL_FRAMEBUFFER_BINDING: u32 = 0x8CA6;
    type GetIntegerv = unsafe extern "C" fn(u32, *mut c_int);
    type ProcLoader = unsafe extern "C" fn(*const c_char) -> *mut c_void;

    /// How GL functions are found for the context GTK created: EGL on
    /// Wayland, GLX on X11 (by display type, as in mpv-examples), with a
    /// plain dlsym fallback for core functions.
    struct Gl {
        loader: Option<(Library, ProcLoader)>,
        fallback: Vec<Library>,
        get_integerv: Option<GetIntegerv>,
        display: Option<(c_int, *mut c_void)>,
    }

    // SAFETY: read-only after init; the display pointer is only handed to mpv.
    unsafe impl Send for Gl {}
    unsafe impl Sync for Gl {}

    fn gl() -> &'static Gl {
        static GL: OnceLock<Gl> = OnceLock::new();
        GL.get_or_init(Gl::load)
    }

    impl Gl {
        fn load() -> Gl {
            let open = |name: &str| unsafe { Library::new(name) }.ok();
            let display = gtk::gdk::Display::default();
            let kind = display.as_ref().map(|d| d.type_().name().to_owned()).unwrap_or_default();
            let wayland = kind.contains("Wayland");

            let loader = if wayland {
                open("libEGL.so.1").and_then(|l| {
                    let f = unsafe { l.get::<ProcLoader>(b"eglGetProcAddress\0") }.ok().map(|s| *s)?;
                    Some((l, f))
                })
            } else {
                open("libGL.so.1").and_then(|l| {
                    let f = unsafe { l.get::<ProcLoader>(b"glXGetProcAddressARB\0") }.ok().map(|s| *s)?;
                    Some((l, f))
                })
            };
            let fallback: Vec<Library> =
                ["libGL.so.1", "libOpenGL.so.0", "libGLESv2.so.2"].iter().filter_map(|n| open(n)).collect();

            // Display handle for hardware-decoding interop (VA-API).
            let display_ptr = display.as_ref().and_then(|d| {
                use gtk::glib::translate::ToGlibPtr;
                let gdk_display: *mut gtk::gdk::ffi::GdkDisplay = d.to_glib_none().0;
                let this = libloading::os::unix::Library::this();
                let (sym, kind): (&[u8], c_int) = if wayland {
                    (b"gdk_wayland_display_get_wl_display\0", libmpv::RENDER_PARAM_WL_DISPLAY)
                } else {
                    (b"gdk_x11_display_get_xdisplay\0", libmpv::RENDER_PARAM_X11_DISPLAY)
                };
                type Getter = unsafe extern "C" fn(*mut gtk::gdk::ffi::GdkDisplay) -> *mut c_void;
                let get = unsafe { this.get::<Getter>(sym) }.ok()?;
                // SAFETY: matching display type, valid GdkDisplay.
                Some((kind, unsafe { get(gdk_display) }))
            });

            let mut gl = Gl { loader, fallback, get_integerv: None, display: display_ptr };
            let p = gl.resolve(c"glGetIntegerv");
            // SAFETY: glGetIntegerv has this signature.
            gl.get_integerv = (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, GetIntegerv>(p) });
            eprintln!("[embed] GL via {} ({kind})", if wayland { "EGL" } else { "GLX" });
            gl
        }

        fn resolve(&self, name: &CStr) -> *mut c_void {
            if let Some((_, f)) = &self.loader {
                // SAFETY: valid NUL-terminated name.
                let p = unsafe { f(name.as_ptr()) };
                if !p.is_null() {
                    return p;
                }
            }
            for lib in &self.fallback {
                if let Ok(s) = unsafe { lib.get::<*mut c_void>(name.to_bytes_with_nul()) } {
                    return *s;
                }
            }
            std::ptr::null_mut()
        }
    }

    unsafe extern "C" fn get_proc_address(_ctx: *mut c_void, name: *const c_char) -> *mut c_void {
        // SAFETY: mpv passes a valid C string.
        gl().resolve(unsafe { CStr::from_ptr(name) })
    }
}
