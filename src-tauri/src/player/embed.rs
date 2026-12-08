//! Video inside the app window, under the page: mpv draws the picture,
//! the page above it goes see-through and draws the player controls
//! (`PlayerOverlay.svelte`). Keys still go to mpv, so its shortcuts work as
//! in the separate window. If a platform can't do it, playback uses mpv's
//! own window.
//!
//! - Linux (GTK3 + WebKitGTK): at startup the webview is moved into a
//!   `gtk::Overlay` above a `gtk::GLArea` and made transparent; mpv draws
//!   into the GLArea through libmpv's render API (the layering used by
//!   miteiru and stremio-accru; GL wiring after mpv-examples' GTK sample).
//! - Windows (WebView2): the app window is transparent
//!   (`tauri.windows.conf.json`) and a borderless window right under it,
//!   covering its client area, hosts mpv's own video window (`wid`), so the
//!   video shows where the page is. (Not a child window: WebView2 shows
//!   through to what is behind the whole window, never to a sibling.) The
//!   app window is owned by the host, which keeps it above, and the host
//!   follows its position and size. mpv's window is disabled (input goes to
//!   the page).
//! - macOS (WKWebView): an NSView under the web view, drawn into by
//!   libmpv's render API through a CAOpenGLLayer (`embed_macos.rs`); the
//!   web view stops drawing its background. HDR video turns the layer to
//!   BT.2100 PQ on screens with EDR.

use std::sync::{Arc, OnceLock};

use tauri::{Emitter, Manager};

use super::libmpv::{self, Mpv};
use crate::error::{AppError, Result};

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

/// Set up the window for embedded video. Call once, on the main thread,
/// after the main window exists.
pub fn install(window: &tauri::WebviewWindow) -> Result<()> {
    let _ = APP.set(window.app_handle().clone());
    backend::install(window)
}

/// Embedded playback can be used: the window was set up and libmpv loads.
pub fn available() -> bool {
    backend::installed() && libmpv::api().is_ok()
}

/// The video surface can show HDR (or hand it to a system that maps it).
pub async fn hdr_capable() -> bool {
    backend::hdr_capable().await
}

/// mpv options for drawing into the app window (set after mpv's init, so
/// they win over mpv.conf).
pub fn video_options() -> Vec<(&'static str, String)> {
    backend::video_options()
}

/// Show the video surface and start drawing `mpv` into it.
pub async fn attach(mpv: Arc<Mpv>) -> Result<()> {
    backend::attach(mpv).await?;
    emit_value("embedded-player", true);
    Ok(())
}

/// Take the video off screen (before mpv is destroyed).
pub async fn detach() {
    backend::detach().await;
    emit_value("embedded-player", false);
}

/// The playing video's transfer function changed (mpv `video-params/gamma`,
/// "pq" and "hlg" are HDR): the video surface follows where it has to.
pub fn video_gamma(gamma: &str) {
    backend::video_gamma(gamma);
}

/// Tell the page drawing the player controls.
pub fn emit(event: &str, payload: serde_json::Value) {
    emit_value(event, payload);
}

fn emit_value<T: serde::Serialize + Clone>(event: &str, payload: T) {
    if let Some(app) = APP.get() {
        let _ = app.emit(event, payload);
    }
}

/// mpv's fullscreen property (f key, the controls' button) drives the app
/// window.
pub fn set_fullscreen(on: bool) {
    if let Some(w) = APP.get().and_then(|a| a.get_webview_window("main")) {
        let _ = w.set_fullscreen(on);
    }
}

/// Run `f` on the main (UI) thread later, without waiting.
#[allow(dead_code)]
fn post_main(f: impl FnOnce() + Send + 'static) {
    if let Some(app) = APP.get() {
        let _ = app.run_on_main_thread(f);
    }
}

/// Run `f` on the main (UI) thread and wait for its result.
#[allow(dead_code)]
async fn on_main<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    let app = APP.get().ok_or_else(|| AppError::Player("embedded video isn't set up".into()))?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|e| AppError::Player(e.to_string()))?;
    rx.await.map_err(|_| AppError::Player("the main thread is gone".into()))
}

#[cfg(target_os = "linux")]
use linux as backend;
#[cfg(target_os = "macos")]
use macos as backend;
#[cfg(windows)]
use windows as backend;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
use other as backend;

#[cfg(target_os = "macos")]
#[path = "embed_macos.rs"]
mod macos_gl;

#[cfg(target_os = "linux")]
#[path = "embed_wayland.rs"]
mod wayland_video;

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    pub use super::macos_gl::{installed, video_gamma, video_options};

    /// EDR screens show it; others get mpv's tone mapping, in the app.
    pub async fn hdr_capable() -> bool {
        true
    }

    pub fn install(window: &tauri::WebviewWindow) -> Result<()> {
        window
            .with_webview(|w| {
                // SAFETY: runs on the main thread with the window's WKWebView.
                if let Err(e) = unsafe { super::macos_gl::setup(w.inner()) } {
                    eprintln!("[embed] {e}");
                }
            })
            .map_err(|e| AppError::Player(format!("embedded video setup: {e}")))?;
        // A paused picture is redrawn at the new size.
        window.on_window_event(|e| {
            if matches!(e, tauri::WindowEvent::Resized(_) | tauri::WindowEvent::ScaleFactorChanged { .. }) {
                super::macos_gl::draw();
            }
        });
        Ok(())
    }

    pub async fn attach(mpv: Arc<Mpv>) -> Result<()> {
        on_main(move || super::macos_gl::attach_main(mpv)).await?
    }

    pub async fn detach() {
        let _ = on_main(super::macos_gl::detach_main).await;
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod other {
    use super::*;
    pub fn install(_window: &tauri::WebviewWindow) -> Result<()> {
        Ok(())
    }
    pub fn installed() -> bool {
        false
    }
    pub fn video_options() -> Vec<(&'static str, String)> {
        Vec::new()
    }
    pub async fn attach(_mpv: Arc<Mpv>) -> Result<()> {
        Err(AppError::Player("embedded playback isn't supported on this platform".into()))
    }
    pub async fn detach() {}
    pub fn video_gamma(_gamma: &str) {}
    pub async fn hdr_capable() -> bool {
        false
    }
}

#[cfg(windows)]
mod windows {
    use std::sync::atomic::{AtomicIsize, Ordering};

    use std::sync::atomic::AtomicBool;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{BLACK_BRUSH, ClientToScreen, GetStockObject, HBRUSH};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, GWL_EXSTYLE, GWLP_HWNDPARENT, GetClientRect, GetWindowLongPtrW, IsIconic,
        IsWindowVisible, RegisterClassW, SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, WNDCLASSW, WS_CLIPCHILDREN, WS_DISABLED, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_POPUP,
    };

    use super::*;

    /// The app window and the window mpv draws into (as isize).
    static PARENT: AtomicIsize = AtomicIsize::new(0);
    static HOST: AtomicIsize = AtomicIsize::new(0);
    /// Whether a video is playing: the host shows only then.
    static WANTED: AtomicBool = AtomicBool::new(false);

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: default handling for our plain child window.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    pub fn install(window: &tauri::WebviewWindow) -> Result<()> {
        let err = |e: &dyn std::fmt::Display| AppError::Player(format!("embedded video setup: {e}"));
        let parent = window.hwnd().map_err(|e| err(&e))?.0 as HWND;
        let host = create_host(parent);
        if host.is_null() {
            return Err(err(&std::io::Error::last_os_error()));
        }
        // The app window is owned by the host: an owned window always stays
        // above its owner, so the host is right under the app window in the
        // z-order, wherever that goes. An owned window has no taskbar button
        // unless it asks for one.
        // SAFETY: both windows belong to this thread.
        unsafe {
            let ex = GetWindowLongPtrW(parent, GWL_EXSTYLE);
            SetWindowLongPtrW(parent, GWL_EXSTYLE, ex | WS_EX_APPWINDOW as isize);
            SetWindowLongPtrW(parent, GWLP_HWNDPARENT, host as isize);
        }
        PARENT.store(parent as isize, Ordering::SeqCst);
        HOST.store(host as isize, Ordering::SeqCst);
        place();
        // The host follows the app window's client area.
        window.on_window_event(|e| match e {
            tauri::WindowEvent::Resized(_)
            | tauri::WindowEvent::Moved(_)
            | tauri::WindowEvent::ScaleFactorChanged { .. } => place(),
            tauri::WindowEvent::Destroyed => {
                WANTED.store(false, Ordering::SeqCst);
                place()
            }
            _ => {}
        });
        Ok(())
    }

    /// The (hidden) top-level window mpv draws into, under the app window
    /// and covering its client area. WebView2 only shows through to what is
    /// behind the whole window (the app window is transparent), never to a
    /// child window beneath it, so the video can't be a child. Null on
    /// failure.
    fn create_host(parent: HWND) -> HWND {
        let class = wide("JellyRustVideo");
        // SAFETY: plain Win32 window creation on the UI thread; the class
        // name buffer outlives the calls that read it.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(host_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: GetStockObject(BLACK_BRUSH) as HBRUSH,
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            RegisterClassW(&wc);
            let (x, y, w, h) = client_area(parent);
            CreateWindowExW(
                // No focus, no taskbar button, no Alt-Tab entry.
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                std::ptr::null(),
                // Disabled: clicks and keys go to the app window above.
                WS_POPUP | WS_CLIPCHILDREN | WS_DISABLED,
                x,
                y,
                w,
                h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        }
    }

    /// `parent`'s client area in screen coordinates: x, y, width, height.
    fn client_area(parent: HWND) -> (i32, i32, i32, i32) {
        // SAFETY: a window of this thread.
        unsafe {
            let mut r: RECT = std::mem::zeroed();
            GetClientRect(parent, &mut r);
            let mut origin = POINT { x: 0, y: 0 };
            ClientToScreen(parent, &mut origin);
            (origin.x, origin.y, r.right - r.left, r.bottom - r.top)
        }
    }

    pub fn installed() -> bool {
        HOST.load(Ordering::SeqCst) != 0
    }

    /// mpv switches the swap chain to the video's colour space itself.
    pub fn video_gamma(_gamma: &str) {}

    pub async fn hdr_capable() -> bool {
        true
    }

    pub fn video_options() -> Vec<(&'static str, String)> {
        let mut options = vec![
            ("wid", HOST.load(Ordering::SeqCst).to_string()),
            ("vo", "gpu-next".into()),
            ("gpu-api", "d3d11".into()),
            ("d3d11-flip", flip().into()),
        ];
        if flip() == "yes" {
            // HDR10 needs a flip-model swap chain in 10-bit; mpv then
            // switches it to the display's colour space (PQ when Windows HDR
            // is on, SDR otherwise) and tone-maps to what the display takes.
            options.extend([
                ("d3d11-output-format", "rgb10_a2".into()),
                ("d3d11-output-csp", "auto".into()),
                ("target-colorspace-hint", "yes".into()),
            ]);
        } else {
            // Bit-block transfer is an 8-bit sRGB surface: mpv.conf's
            // colorspace hint would have it send PQ there (washed out).
            options.push(("target-colorspace-hint", "no".into()));
        }
        options
    }

    /// JELLYRUST_D3D11_FLIP=no goes back to bit-block transfer, the SDR-only
    /// presentation used up to 2.3.
    fn flip() -> &'static str {
        match std::env::var("JELLYRUST_D3D11_FLIP").as_deref() {
            Ok("no") => "no",
            _ => "yes",
        }
    }

    /// Put the host on the app window's client area, shown while a video
    /// plays and the app window is on screen. UI thread.
    fn place() {
        let (parent, host) = (PARENT.load(Ordering::SeqCst) as HWND, HOST.load(Ordering::SeqCst) as HWND);
        if host.is_null() {
            return;
        }
        // SAFETY: both windows belong to this thread.
        unsafe {
            let visible = WANTED.load(Ordering::SeqCst) && IsWindowVisible(parent) != 0 && IsIconic(parent) == 0;
            if visible {
                let (x, y, w, h) = client_area(parent);
                SetWindowPos(host, std::ptr::null_mut(), x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
            }
            ShowWindow(host, if visible { SW_SHOWNA } else { SW_HIDE });
        }
    }

    fn show(on: bool) {
        WANTED.store(on, Ordering::SeqCst);
        place();
    }

    pub async fn attach(_mpv: Arc<Mpv>) -> Result<()> {
        // mpv was created with `wid` = the host: it draws there by itself.
        on_main(|| show(true)).await
    }

    pub async fn detach() {
        let _ = on_main(|| show(false)).await;
    }

    #[cfg(test)]
    mod tests {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        use serde_json::{Value, json};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };

        use super::*;

        /// mpv brings its video output up inside our host window, with the
        /// options the app uses. Needs libmpv-2.dll (`JELLYRUST_LIBMPV`) and
        /// a desktop: `cargo test -- --ignored`.
        #[test]
        #[ignore = "needs libmpv and a desktop"]
        fn mpv_draws_into_the_host_window() {
            let class = wide("STATIC");
            // SAFETY: a plain top-level window standing in for the app's.
            let parent = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    std::ptr::null(),
                    WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                    0,
                    0,
                    640,
                    400,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    GetModuleHandleW(std::ptr::null()),
                    std::ptr::null(),
                )
            };
            assert!(!parent.is_null(), "{}", std::io::Error::last_os_error());
            let host = create_host(parent);
            assert!(!host.is_null(), "{}", std::io::Error::last_os_error());
            PARENT.store(parent as isize, Ordering::SeqCst);
            HOST.store(host as isize, Ordering::SeqCst);
            show(true);

            let mut forced = vec![("ao", "null".to_owned()), ("idle", "yes".to_owned())];
            forced.extend(video_options());
            let forced: Vec<(&str, &str)> = forced.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let mpv = Mpv::new(&[("config", "no"), ("load-scripts", "no")], &forced).unwrap();
            mpv.observe(1, "video-out-params").unwrap();
            mpv.command(&json!(["loadfile", "av://lavfi:testsrc=duration=5:size=320x240:rate=25"])).unwrap();

            let (tx, rx) = mpsc::channel();
            let events = {
                let mpv = mpv.clone();
                std::thread::spawn(move || {
                    while let Some(v) = mpv.next_event() {
                        if tx.send(v).is_err() {
                            break;
                        }
                    }
                })
            };
            // Our windows belong to this thread: keep their messages flowing.
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut params = Value::Null;
            while Instant::now() < deadline && params.is_null() {
                // SAFETY: standard message pump for this thread's windows.
                unsafe {
                    let mut msg: MSG = std::mem::zeroed();
                    while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                while let Ok(v) = rx.try_recv() {
                    eprintln!("{v}");
                    if v["name"] == "video-out-params" && v["data"].is_object() {
                        params = v["data"].clone();
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            mpv.command(&json!(["quit"])).unwrap();
            drop(rx);
            let _ = events.join();
            assert!(params.is_object(), "mpv's video output never came up in the host window");
            assert_eq!(params["w"], 320);
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::cell::RefCell;
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::on_main;

    use gtk::prelude::*;
    use libloading::Library;

    use super::*;
    use crate::error::AppError;
    use crate::player::libmpv::{self, Render};
    use super::wayland_video as wl;

    /// The GLArea and, while playing, mpv's renderer; or, where the
    /// compositor has colour management, our own subsurface under the
    /// window (`embed_wayland.rs`, HDR). GTK main thread only.
    struct View {
        area: gtk::GLArea,
        render: RefCell<Option<Render>>,
        /// The area under the webview: where the subsurface goes.
        overlay: gtk::Overlay,
        window: gtk::ApplicationWindow,
        /// GTK's connection with our globals, once tried (`None` inside:
        /// no subsurface on this system).
        host: RefCell<Option<Option<wl::Host>>>,
        video: RefCell<Option<wl::Video>>,
        mpv: RefCell<Option<Arc<Mpv>>>,
    }

    thread_local! {
        static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    }

    static INSTALLED: AtomicBool = AtomicBool::new(false);

    pub fn installed() -> bool {
        INSTALLED.load(Ordering::SeqCst)
    }

    /// HDR video turns the subsurface to BT.2100 PQ (the GLArea is SDR:
    /// mpv tone-maps).
    pub fn video_gamma(gamma: &str) {
        let hdr = matches!(gamma, "pq" | "hlg");
        gtk::glib::MainContext::default().invoke(move || {
            VIEW.with(|v| {
                let v = v.borrow();
                let Some(view) = v.as_ref() else { return };
                let (mut host, mut video, mpv) = (view.host.borrow_mut(), view.video.borrow_mut(), view.mpv.borrow());
                if let (Some(Some(host)), Some(video), Some(mpv)) = (host.as_mut(), video.as_mut(), mpv.as_ref()) {
                    video.set_hdr(host, mpv, hdr);
                    video.draw();
                }
            })
        });
    }

    /// mpv renders for us through the render API.
    pub fn video_options() -> Vec<(&'static str, String)> {
        vec![("vo", "libmpv".into())]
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
        // The subsurface follows the area under the webview.
        overlay.connect_size_allocate(|overlay, _| {
            let Some(at) = wl::geometry(overlay) else { return };
            VIEW.with(|v| {
                let v = v.borrow();
                let Some(view) = v.as_ref() else { return };
                let (host, mut video) = (view.host.borrow(), view.video.borrow_mut());
                if let (Some(Some(host)), Some(video)) = (host.as_ref(), video.as_mut()) {
                    video.place(host, at);
                    video.draw();
                }
            });
        });

        // The page decides what's opaque (its CSS background), so the video
        // shows through only where the player view is transparent.
        window
            .with_webview(|w| {
                use webkit2gtk::WebViewExt;
                w.inner().set_background_color(&gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
            })
            .map_err(|e| err(&e))?;

        let gtk_window = window.gtk_window().map_err(|e| err(&e))?;
        VIEW.with(|v| {
            *v.borrow_mut() = Some(View {
                area,
                render: RefCell::new(None),
                overlay,
                window: gtk_window,
                host: RefCell::new(None),
                video: RefCell::new(None),
                mpv: RefCell::new(None),
            })
        });
        INSTALLED.store(true, Ordering::SeqCst);
        Ok(())
    }


    /// Show the video surface and start drawing `mpv` into it.
    pub async fn attach(mpv: Arc<Mpv>) -> Result<()> {
        on_main(move || attach_main(mpv)).await?
    }

    fn attach_main(mpv: Arc<Mpv>) -> Result<()> {
        VIEW.with(|v| {
            let v = v.borrow();
            let view = v.as_ref().ok_or_else(|| AppError::Player("embedded video isn't set up".into()))?;
            if view.render.borrow().is_some() || view.video.borrow().is_some() {
                return Ok(()); // already attached (next episode)
            }
            match attach_subsurface(view, &mpv) {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(e) => eprintln!("[embed] {e}; drawing in the window"),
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

    /// HDR needs our subsurface (the compositor's colour management).
    pub async fn hdr_capable() -> bool {
        on_main(|| {
            VIEW.with(|v| {
                let v = v.borrow();
                let Some(view) = v.as_ref() else { return false };
                let mut host = view.host.borrow_mut();
                host.get_or_insert_with(new_host).is_some()
            })
        })
        .await
        .unwrap_or(false)
    }

    /// Draw into our own subsurface when the compositor has colour
    /// management (`Ok(false)`: not on this system).
    fn attach_subsurface(view: &View, mpv: &Arc<Mpv>) -> Result<bool> {
        let mut host = view.host.borrow_mut();
        let host = host.get_or_insert_with(new_host);
        let Some(host) = host.as_mut() else { return Ok(false) };
        let at = wl::geometry(&view.overlay).ok_or_else(|| AppError::Player("the video area has no place".into()))?;
        let mut video = wl::Video::new(host, mpv.clone(), at, get_proc_address, gl().display)?;
        video.set_render_update(Box::new(|| {
            gtk::glib::MainContext::default().invoke(|| {
                VIEW.with(|v| {
                    if let Some(video) = v.borrow().as_ref().and_then(|view| view.video.try_borrow().ok())
                        && let Some(video) = video.as_ref()
                    {
                        video.draw();
                    }
                })
            });
        }));
        video.draw();
        *view.video.borrow_mut() = Some(video);
        *view.mpv.borrow_mut() = Some(mpv.clone());
        // The window commits the subsurface's position.
        view.window.queue_draw();
        Ok(true)
    }

    /// GTK's connection and our globals, if this is Wayland with colour
    /// management, a see-through window, and not turned off with
    /// `JELLYRUST_VIDEO_SUBSURFACE=0`.
    fn new_host() -> Option<wl::Host> {
        if std::env::var("JELLYRUST_VIDEO_SUBSURFACE").as_deref() == Ok("0") {
            return None;
        }
        let (display, parent) = VIEW.with(|v| {
            let v = v.borrow();
            let view = v.as_ref()?;
            let rgba = WidgetExt::screen(&view.window).and_then(|s| s.rgba_visual());
            if rgba.is_none() || view.window.visual() != rgba {
                eprintln!("[embed] the window isn't see-through: no video subsurface");
                return None;
            }
            Some((wl_display()?, wl_surface(&view.window)?))
        })?;
        // SAFETY: GTK's display and the window's surface, alive with the app.
        match unsafe { wl::Host::new(display, parent) } {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("[embed] {e}");
                None
            }
        }
    }

    /// GTK's `wl_display` (Wayland only).
    pub(super) fn wl_display() -> Option<*mut c_void> {
        gl().display.filter(|(kind, p)| *kind == libmpv::RENDER_PARAM_WL_DISPLAY && !p.is_null()).map(|(_, p)| p)
    }

    /// The window's `wl_surface` (Wayland, once mapped).
    fn wl_surface(window: &gtk::ApplicationWindow) -> Option<*mut c_void> {
        use gtk::glib::translate::ToGlibPtr;
        let gdk_window = window.window()?;
        let ptr: *mut gtk::gdk::ffi::GdkWindow = gdk_window.to_glib_none().0;
        type Getter = unsafe extern "C" fn(*mut gtk::gdk::ffi::GdkWindow) -> *mut c_void;
        let this = libloading::os::unix::Library::this();
        // SAFETY: a GdkWaylandWindow (we're on Wayland), alive.
        let get = unsafe { this.get::<Getter>(b"gdk_wayland_window_get_wl_surface\0") }.ok()?;
        let s = unsafe { get(ptr) };
        (!s.is_null()).then_some(s)
    }

    /// Stop drawing, free the renderer (before mpv is destroyed) and hide
    /// the video surface.
    pub async fn detach() {
        let _ = on_main(|| {
            VIEW.with(|v| {
                if let Some(view) = v.borrow().as_ref() {
                    view.mpv.borrow_mut().take();
                    if let Some(video) = view.video.borrow_mut().take() {
                        if let Some(Some(host)) = view.host.borrow().as_ref() {
                            video.close(host);
                        }
                        view.window.queue_draw();
                    }
                    if view.render.borrow().is_some() {
                        view.area.make_current();
                        view.render.borrow_mut().take(); // frees with the context current
                    }
                    view.area.hide();
                }
            })
        })
        .await;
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
