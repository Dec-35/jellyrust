//! HDR-capable video under the window on Wayland: our own `wl_subsurface`
//! placed below the GTK window's surface, drawn by libmpv's render API
//! through EGL in 10-bit, with a colour description from
//! `wp_color_management_v1` (BT.2100 PQ for HDR video on an HDR screen,
//! the compositor's sRGB default otherwise). The window is transparent
//! (`tauri.linux.conf.json`), so the video shows where the page is
//! see-through; the compositor blends the SDR page over the video.
//!
//! Our Wayland objects live on their own event queue on GTK's connection.
//! GTK main thread only.

use std::ffi::{CStr, c_int, c_void};
use std::sync::OnceLock;

use gtk::prelude::*;
use libloading::Library;
use serde_json::json;
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_region::WlRegion;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_subcompositor::WlSubcompositor;
use wayland_client::protocol::wl_subsurface::WlSubsurface;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::color_management::v1::client::wp_color_management_surface_feedback_v1::WpColorManagementSurfaceFeedbackV1;
use wayland_protocols::wp::color_management::v1::client::wp_color_management_surface_v1::WpColorManagementSurfaceV1;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    self, Feature, Primaries, RenderIntent, TransferFunction, WpColorManagerV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_creator_params_v1::WpImageDescriptionCreatorParamsV1;
use wayland_protocols::wp::color_management::v1::client::wp_image_description_info_v1::{self, WpImageDescriptionInfoV1};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::{self, WpImageDescriptionV1};

use crate::error::{AppError, Result};
use crate::player::libmpv::{GetProcAddress, Mpv, Render};

fn err(what: impl std::fmt::Display) -> AppError {
    AppError::Player(format!("video subsurface: {what}"))
}

// ---------- Wayland state ----------

#[derive(Default)]
struct State {
    globals: Vec<(u32, String, u32)>,
    features: Vec<Feature>,
    tfs: Vec<TransferFunction>,
    primaries: Vec<Primaries>,
    perceptual: bool,
    /// Outcome of the last image description: ready or failed.
    described: Option<bool>,
    /// The surface's preferred image description, from its info events.
    preferred: Preferred,
}

#[derive(Default, Clone, Copy, Debug)]
struct Preferred {
    pq: bool,
    /// Reference white and the target's peak, cd/m².
    reference: u32,
    target_max: u32,
    done: bool,
}

impl Dispatch<WlRegistry, ()> for State {
    fn event(state: &mut Self, _: &WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            state.globals.push((name, interface, version));
        }
    }
}

impl Dispatch<WpColorManagerV1, ()> for State {
    fn event(state: &mut Self, _: &WpColorManagerV1, event: wp_color_manager_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wp_color_manager_v1::Event as E;
        match event {
            E::SupportedIntent { render_intent: WEnum::Value(RenderIntent::Perceptual) } => state.perceptual = true,
            E::SupportedFeature { feature: WEnum::Value(f) } => state.features.push(f),
            E::SupportedTfNamed { tf: WEnum::Value(t) } => state.tfs.push(t),
            E::SupportedPrimariesNamed { primaries: WEnum::Value(p) } => state.primaries.push(p),
            _ => {}
        }
    }
}

impl Dispatch<WpImageDescriptionV1, ()> for State {
    fn event(state: &mut Self, _: &WpImageDescriptionV1, event: wp_image_description_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wp_image_description_v1::Event as E;
        match event {
            E::Ready { .. } | E::Ready2 { .. } => state.described = Some(true),
            E::Failed { msg, .. } => {
                eprintln!("[embed] image description failed: {msg}");
                state.described = Some(false);
            }
            _ => {}
        }
    }
}

impl Dispatch<WpImageDescriptionInfoV1, ()> for State {
    fn event(state: &mut Self, _: &WpImageDescriptionInfoV1, event: wp_image_description_info_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wp_image_description_info_v1::Event as E;
        let p = &mut state.preferred;
        match event {
            E::TfNamed { tf: WEnum::Value(tf) } => p.pq = tf == TransferFunction::St2084Pq,
            E::Luminances { reference_lum, .. } => p.reference = reference_lum,
            E::TargetLuminance { max_lum, .. } => p.target_max = max_lum,
            E::Done => p.done = true,
            _ => {}
        }
    }
}

delegate_noop!(State: WlCompositor);
delegate_noop!(State: WlSubcompositor);
delegate_noop!(State: WlSubsurface);
delegate_noop!(State: WlRegion);
delegate_noop!(State: ignore WlSurface);
delegate_noop!(State: WpColorManagementSurfaceV1);
delegate_noop!(State: ignore WpColorManagementSurfaceFeedbackV1);
delegate_noop!(State: WpImageDescriptionCreatorParamsV1);

/// GTK's Wayland connection with our globals, when the compositor can
/// describe a BT.2100 PQ surface.
pub struct Host {
    conn: Connection,
    queue: EventQueue<State>,
    state: State,
    compositor: WlCompositor,
    subcompositor: WlSubcompositor,
    color: WpColorManagerV1,
    /// The GTK window's surface (not ours: only passed in requests).
    parent: WlSurface,
}

impl Host {
    /// Connect our queue to GTK's display and check the compositor.
    /// `display` is GTK's `wl_display`, `parent` the window's `wl_surface`.
    ///
    /// # Safety
    /// Both pointers are live for the app's life (GTK owns them).
    pub unsafe fn new(display: *mut c_void, parent: *mut c_void) -> Result<Host> {
        if display.is_null() || parent.is_null() {
            return Err(err("no Wayland surface"));
        }
        // SAFETY: GTK's live wl_display; GTK keeps dispatching its own queue.
        let conn = Connection::from_backend(unsafe { Backend::from_foreign_display(display.cast()) });
        let mut queue = conn.new_event_queue::<State>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let mut state = State::default();
        queue.roundtrip(&mut state).map_err(err)?;

        let find = |name: &str, max: u32| state.globals.iter().find(|g| g.1 == name).map(|g| (g.0, g.2.min(max)));
        let (Some(comp), Some(sub), Some(cm)) =
            (find("wl_compositor", 4), find("wl_subcompositor", 1), find("wp_color_manager_v1", 2))
        else {
            return Err(err("the compositor has no colour management"));
        };
        let compositor: WlCompositor = registry.bind(comp.0, comp.1, &qh, ());
        let subcompositor: WlSubcompositor = registry.bind(sub.0, sub.1, &qh, ());
        let color: WpColorManagerV1 = registry.bind(cm.0, cm.1, &qh, ());
        queue.roundtrip(&mut state).map_err(err)?;
        let ok = state.perceptual
            && state.features.contains(&Feature::Parametric)
            && state.tfs.contains(&TransferFunction::St2084Pq)
            && state.primaries.contains(&Primaries::Bt2020);
        if !ok {
            return Err(err("the compositor can't describe BT.2100 PQ"));
        }
        // SAFETY: GTK's live wl_surface for the window.
        let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), parent.cast()) }.map_err(err)?;
        let parent = WlSurface::from_id(&conn, id).map_err(err)?;
        Ok(Host { conn, queue, state, compositor, subcompositor, color, parent })
    }

    fn roundtrip(&mut self) {
        if let Err(e) = self.queue.roundtrip(&mut self.state) {
            eprintln!("[embed] Wayland: {e}");
        }
    }
}

// ---------- The video surface ----------

/// Where the video goes, in the window surface's coordinates (logical
/// pixels), and the scale of its buffer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: i32,
}

/// While playing: our surface under the window and mpv's renderer on it.
pub struct Video {
    surface: WlSurface,
    subsurface: WlSubsurface,
    cm_surface: WpColorManagementSurfaceV1,
    egl: EglSurface,
    render: Option<Render>,
    geometry: Geometry,
    hdr: bool,
}

impl Video {
    pub fn new(host: &mut Host, mpv: std::sync::Arc<Mpv>, at: Geometry, get_proc_address: GetProcAddress, display: Option<(c_int, *mut c_void)>) -> Result<Video> {
        let qh = host.queue.handle();
        let surface = host.compositor.create_surface(&qh, ());
        let subsurface = host.subcompositor.get_subsurface(&surface, &host.parent, &qh, ());
        subsurface.place_below(&host.parent);
        subsurface.set_desync();
        subsurface.set_position(at.x, at.y);
        // Input goes to the window above; the video is opaque.
        let none = host.compositor.create_region(&qh, ());
        surface.set_input_region(Some(&none));
        none.destroy();
        let all = host.compositor.create_region(&qh, ());
        all.add(0, 0, i32::MAX, i32::MAX);
        surface.set_opaque_region(Some(&all));
        all.destroy();
        surface.set_buffer_scale(at.scale);
        let cm_surface = host.color.get_surface(&surface, &qh, ());

        let egl = EglSurface::new(&surface, at.w * at.scale, at.h * at.scale);
        let egl = match egl {
            Ok(e) => e,
            Err(e) => {
                cm_surface.destroy();
                subsurface.destroy();
                surface.destroy();
                let _ = host.conn.flush();
                return Err(e);
            }
        };
        let mut video = Video { surface, subsurface, cm_surface, egl, render: None, geometry: at, hdr: false };
        let saved = egl_api().map(|a| a.save());
        video.egl.make_current();
        // SAFETY: our context is current; get_proc_address resolves EGL/GL
        // functions for it.
        let render = unsafe { Render::new(mpv, get_proc_address, display) };
        if let Some(s) = saved {
            s.restore();
        }
        let mut render = render?;
        render.set_depth(video.egl.depth);
        video.render = Some(render);
        let _ = host.conn.flush();
        eprintln!("[embed] video subsurface, {} bits per component", video.egl.depth);
        Ok(video)
    }

    pub fn set_render_update(&mut self, f: Box<dyn Fn() + Send + Sync>) {
        if let Some(r) = self.render.as_mut() {
            r.on_update(f);
        }
    }

    /// Follow the area the video shows in.
    pub fn place(&mut self, host: &Host, at: Geometry) {
        if at == self.geometry {
            return;
        }
        if (at.x, at.y) != (self.geometry.x, self.geometry.y) {
            // Applied with the window's next commit.
            self.subsurface.set_position(at.x, at.y);
        }
        if at.scale != self.geometry.scale {
            self.surface.set_buffer_scale(at.scale);
        }
        self.egl.resize(at.w * at.scale, at.h * at.scale);
        self.geometry = at;
        let _ = host.conn.flush();
    }

    /// Draw mpv's current frame and present it.
    pub fn draw(&self) {
        let Some(render) = self.render.as_ref() else { return };
        let Some(api) = egl_api() else { return };
        let saved = api.save();
        self.egl.make_current();
        render.wants_frame(); // acknowledges the update
        render.draw(0, self.egl.w, self.egl.h, true);
        self.egl.swap();
        saved.restore();
    }

    /// HDR video: describe the surface as BT.2100 PQ and have mpv render
    /// PQ / BT.2020, if the screen is HDR (the compositor's preferred
    /// description). Otherwise unset (sRGB) and mpv tone-maps.
    pub fn set_hdr(&mut self, host: &mut Host, mpv: &Mpv, video_hdr: bool) {
        let on = video_hdr && self.egl.depth >= 10 && (hdr_forced() || self.screen_is_hdr(host));
        if on == self.hdr {
            return;
        }
        let qh = host.queue.handle();
        if on {
            let creator = host.color.create_parametric_creator(&qh, ());
            creator.set_tf_named(TransferFunction::St2084Pq);
            creator.set_primaries_named(Primaries::Bt2020);
            let desc = creator.create(&qh, ());
            host.state.described = None;
            for _ in 0..3 {
                host.roundtrip();
                if host.state.described.is_some() {
                    break;
                }
            }
            let ready = host.state.described == Some(true);
            if ready {
                self.cm_surface.set_image_description(&desc, RenderIntent::Perceptual);
            }
            desc.destroy();
            if !ready {
                return;
            }
        } else {
            self.cm_surface.unset_image_description();
        }
        let (trc, prim) = if on { ("pq", "bt.2020") } else { ("auto", "auto") };
        let _ = mpv.set_property("target-trc", &json!(trc));
        let _ = mpv.set_property("target-prim", &json!(prim));
        self.hdr = on;
        // The description applies with the next frame's commit.
        self.surface.commit();
        let _ = host.conn.flush();
        eprintln!("[embed] HDR output {}", if on { "on" } else { "off" });
    }

    /// Whether the compositor prefers HDR for our surface: PQ, or a target
    /// peak well above reference white.
    fn screen_is_hdr(&self, host: &mut Host) -> bool {
        let qh = host.queue.handle();
        let feedback = host.color.get_surface_feedback(&self.surface, &qh, ());
        let desc = feedback.get_preferred_parametric(&qh, ());
        host.state.described = None;
        host.roundtrip();
        let mut p = Preferred::default();
        if host.state.described == Some(true) {
            host.state.preferred = Preferred::default();
            let info = desc.get_information(&qh, ());
            host.roundtrip();
            drop(info); // destroyed by the server with `done`
            p = host.state.preferred;
        }
        desc.destroy();
        feedback.destroy();
        eprintln!("[embed] preferred image description: {p:?}");
        p.done && (p.pq || (p.reference > 0 && p.target_max > p.reference * 3 / 2))
    }

    /// Free the renderer (with its context current) and the surface.
    pub fn close(mut self, host: &Host) {
        if let Some(api) = egl_api() {
            let saved = api.save();
            self.egl.make_current();
            drop(self.render.take());
            saved.restore();
        }
        self.egl.destroy();
        self.cm_surface.destroy();
        self.subsurface.destroy();
        self.surface.destroy();
        let _ = host.conn.flush();
    }
}

/// `JELLYRUST_HDR=force`: describe HDR video as PQ even on an SDR screen
/// (the compositor tone-maps), for testing.
fn hdr_forced() -> bool {
    std::env::var("JELLYRUST_HDR").as_deref() == Ok("force")
}

// ---------- EGL ----------

type EglDisplay = *mut c_void;
type EglConfig = *mut c_void;
type EglContext = *mut c_void;
type EglSurfaceHandle = *mut c_void;

const EGL_NONE: i32 = 0x3038;
const EGL_ALPHA_SIZE: i32 = 0x3021;
const EGL_BLUE_SIZE: i32 = 0x3022;
const EGL_GREEN_SIZE: i32 = 0x3023;
const EGL_RED_SIZE: i32 = 0x3024;
const EGL_SURFACE_TYPE: i32 = 0x3033;
const EGL_RENDERABLE_TYPE: i32 = 0x3040;
const EGL_WINDOW_BIT: i32 = 0x0004;
const EGL_OPENGL_BIT: i32 = 0x0008;
const EGL_OPENGL_API: u32 = 0x30A2;
const EGL_CONTEXT_MAJOR_VERSION: i32 = 0x3098;
const EGL_CONTEXT_MINOR_VERSION: i32 = 0x30FB;
const EGL_CONTEXT_OPENGL_PROFILE_MASK: i32 = 0x30FD;
const EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT: i32 = 0x0001;
const EGL_DRAW: i32 = 0x3059;
const EGL_READ: i32 = 0x305A;

struct EglApi {
    _lib: Library,
    _wl: Library,
    get_display: unsafe extern "C" fn(*mut c_void) -> EglDisplay,
    initialize: unsafe extern "C" fn(EglDisplay, *mut i32, *mut i32) -> u32,
    bind_api: unsafe extern "C" fn(u32) -> u32,
    query_api: unsafe extern "C" fn() -> u32,
    choose_config: unsafe extern "C" fn(EglDisplay, *const i32, *mut EglConfig, i32, *mut i32) -> u32,
    get_config_attrib: unsafe extern "C" fn(EglDisplay, EglConfig, i32, *mut i32) -> u32,
    create_context: unsafe extern "C" fn(EglDisplay, EglConfig, EglContext, *const i32) -> EglContext,
    destroy_context: unsafe extern "C" fn(EglDisplay, EglContext) -> u32,
    create_window_surface: unsafe extern "C" fn(EglDisplay, EglConfig, *mut c_void, *const isize) -> EglSurfaceHandle,
    destroy_surface: unsafe extern "C" fn(EglDisplay, EglSurfaceHandle) -> u32,
    make_current: unsafe extern "C" fn(EglDisplay, EglSurfaceHandle, EglSurfaceHandle, EglContext) -> u32,
    get_current_display: unsafe extern "C" fn() -> EglDisplay,
    get_current_context: unsafe extern "C" fn() -> EglContext,
    get_current_surface: unsafe extern "C" fn(i32) -> EglSurfaceHandle,
    swap_interval: unsafe extern "C" fn(EglDisplay, i32) -> u32,
    swap_buffers: unsafe extern "C" fn(EglDisplay, EglSurfaceHandle) -> u32,
    window_create: unsafe extern "C" fn(*mut c_void, c_int, c_int) -> *mut c_void,
    window_resize: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, c_int),
    window_destroy: unsafe extern "C" fn(*mut c_void),
}

// SAFETY: plain C function pointers; used on the GTK main thread.
unsafe impl Send for EglApi {}
unsafe impl Sync for EglApi {}

fn egl_api() -> Option<&'static EglApi> {
    static API: OnceLock<Option<EglApi>> = OnceLock::new();
    API.get_or_init(|| {
        // SAFETY: the system EGL and wayland-egl libraries; each symbol is
        // read as its C signature.
        unsafe {
            let lib = Library::new("libEGL.so.1").ok()?;
            let wl = Library::new("libwayland-egl.so.1").ok()?;
            fn sym<T: Copy>(lib: &Library, name: &CStr) -> Option<T> {
                // SAFETY: caller passes the symbol's matching type.
                unsafe { lib.get::<T>(name.to_bytes_with_nul()).ok().map(|s| *s) }
            }
            Some(EglApi {
                get_display: sym(&lib, c"eglGetDisplay")?,
                initialize: sym(&lib, c"eglInitialize")?,
                bind_api: sym(&lib, c"eglBindAPI")?,
                query_api: sym(&lib, c"eglQueryAPI")?,
                choose_config: sym(&lib, c"eglChooseConfig")?,
                get_config_attrib: sym(&lib, c"eglGetConfigAttrib")?,
                create_context: sym(&lib, c"eglCreateContext")?,
                destroy_context: sym(&lib, c"eglDestroyContext")?,
                create_window_surface: sym(&lib, c"eglCreateWindowSurface")?,
                destroy_surface: sym(&lib, c"eglDestroySurface")?,
                make_current: sym(&lib, c"eglMakeCurrent")?,
                get_current_display: sym(&lib, c"eglGetCurrentDisplay")?,
                get_current_context: sym(&lib, c"eglGetCurrentContext")?,
                get_current_surface: sym(&lib, c"eglGetCurrentSurface")?,
                swap_interval: sym(&lib, c"eglSwapInterval")?,
                swap_buffers: sym(&lib, c"eglSwapBuffers")?,
                window_create: sym(&wl, c"wl_egl_window_create")?,
                window_resize: sym(&wl, c"wl_egl_window_resize")?,
                window_destroy: sym(&wl, c"wl_egl_window_destroy")?,
                _lib: lib,
                _wl: wl,
            })
        }
    })
    .as_ref()
}

/// The EGL state current before we draw (GTK's), put back after: GDK
/// caches which of its contexts is current and wouldn't make it current
/// again.
struct Saved {
    api: u32,
    display: EglDisplay,
    draw: EglSurfaceHandle,
    read: EglSurfaceHandle,
    context: EglContext,
}

impl EglApi {
    fn save(&self) -> Saved {
        // SAFETY: plain EGL queries.
        unsafe {
            Saved {
                api: (self.query_api)(),
                display: (self.get_current_display)(),
                draw: (self.get_current_surface)(EGL_DRAW),
                read: (self.get_current_surface)(EGL_READ),
                context: (self.get_current_context)(),
            }
        }
    }
}

impl Saved {
    fn restore(self) {
        let Some(egl) = egl_api() else { return };
        // SAFETY: the handles were current a moment ago and are GTK's.
        unsafe {
            (egl.bind_api)(self.api);
            if !self.display.is_null() {
                (egl.make_current)(self.display, self.draw, self.read, self.context);
            } else if let Some(d) = egl_display() {
                (egl.make_current)(d, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            }
        }
    }
}

/// GTK's Wayland display as an EGLDisplay (EGL returns the same one for
/// the same native display).
fn egl_display() -> Option<EglDisplay> {
    static DPY: OnceLock<usize> = OnceLock::new();
    let d = *DPY.get_or_init(|| {
        let (Some(egl), Some(native)) = (egl_api(), super::linux::wl_display()) else { return 0 };
        // SAFETY: GTK's live wl_display.
        unsafe {
            let d = (egl.get_display)(native);
            if d.is_null() || (egl.initialize)(d, std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
                return 0;
            }
            d as usize
        }
    });
    (d != 0).then_some(d as EglDisplay)
}

/// Our EGL window surface on the video `wl_surface`: 10-bit colour when the
/// driver has it, 8-bit otherwise.
struct EglSurface {
    display: EglDisplay,
    context: EglContext,
    surface: EglSurfaceHandle,
    window: *mut c_void,
    depth: c_int,
    w: c_int,
    h: c_int,
}

impl EglSurface {
    fn new(wl: &WlSurface, w: c_int, h: c_int) -> Result<EglSurface> {
        let egl = egl_api().ok_or_else(|| err("no EGL"))?;
        let display = egl_display().ok_or_else(|| err("no EGL display"))?;
        let saved = egl.save();
        // SAFETY: EGL calls on GTK's initialised display; out-pointers are
        // valid; the window wraps our live wl_surface.
        let made = unsafe {
            (egl.bind_api)(EGL_OPENGL_API);
            let config = Self::config(egl, display, 10).or_else(|| Self::config(egl, display, 8));
            match config {
                None => Err(err("no EGL config")),
                Some((config, depth)) => {
                    let core = [
                        EGL_CONTEXT_MAJOR_VERSION, 3,
                        EGL_CONTEXT_MINOR_VERSION, 2,
                        EGL_CONTEXT_OPENGL_PROFILE_MASK, EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
                        EGL_NONE,
                    ];
                    let mut context = (egl.create_context)(display, config, std::ptr::null_mut(), core.as_ptr());
                    if context.is_null() {
                        context = (egl.create_context)(display, config, std::ptr::null_mut(), [EGL_NONE].as_ptr());
                    }
                    if context.is_null() {
                        Err(err("no EGL context"))
                    } else {
                        let window = (egl.window_create)(wl.id().as_ptr().cast(), w.max(1), h.max(1));
                        let surface = (egl.create_window_surface)(display, config, window, std::ptr::null());
                        if surface.is_null() {
                            (egl.window_destroy)(window);
                            (egl.destroy_context)(display, context);
                            Err(err("no EGL surface"))
                        } else {
                            (egl.make_current)(display, surface, surface, context);
                            // Never block the GTK thread on the compositor.
                            (egl.swap_interval)(display, 0);
                            Ok(EglSurface { display, context, surface, window, depth, w, h })
                        }
                    }
                }
            }
        };
        saved.restore();
        made
    }

    /// A window config with `bits` per colour component, no alpha
    /// preferred.
    unsafe fn config(egl: &EglApi, display: EglDisplay, bits: i32) -> Option<(EglConfig, c_int)> {
        let attrs = [
            EGL_SURFACE_TYPE, EGL_WINDOW_BIT,
            EGL_RENDERABLE_TYPE, EGL_OPENGL_BIT,
            EGL_RED_SIZE, bits,
            EGL_GREEN_SIZE, bits,
            EGL_BLUE_SIZE, bits,
            EGL_NONE,
        ];
        let mut configs = [std::ptr::null_mut(); 64];
        let mut n = 0;
        // SAFETY: valid display and buffers.
        unsafe {
            if (egl.choose_config)(display, attrs.as_ptr(), configs.as_mut_ptr(), configs.len() as i32, &mut n) == 0 {
                return None;
            }
            let get = |c: EglConfig, a: i32| {
                let mut v = 0;
                (egl.get_config_attrib)(display, c, a, &mut v);
                v
            };
            let exact: Vec<EglConfig> = configs[..n.max(0) as usize]
                .iter()
                .copied()
                .filter(|&c| get(c, EGL_RED_SIZE) == bits && get(c, EGL_GREEN_SIZE) == bits && get(c, EGL_BLUE_SIZE) == bits)
                .collect();
            let best = exact.iter().copied().find(|&c| get(c, EGL_ALPHA_SIZE) == 0).or_else(|| exact.first().copied())?;
            Some((best, bits))
        }
    }

    fn make_current(&self) {
        if let Some(egl) = egl_api() {
            // SAFETY: our live display, surface and context.
            unsafe {
                (egl.bind_api)(EGL_OPENGL_API);
                (egl.make_current)(self.display, self.surface, self.surface, self.context);
            }
        }
    }

    fn resize(&mut self, w: c_int, h: c_int) {
        if let Some(egl) = egl_api() {
            // SAFETY: our live wl_egl_window; applied at the next swap.
            unsafe { (egl.window_resize)(self.window, w.max(1), h.max(1), 0, 0) };
        }
        (self.w, self.h) = (w.max(1), h.max(1));
    }

    fn swap(&self) {
        if let Some(egl) = egl_api() {
            // SAFETY: our context is current on this surface.
            unsafe { (egl.swap_buffers)(self.display, self.surface) };
        }
    }

    fn destroy(&mut self) {
        let Some(egl) = egl_api() else { return };
        // SAFETY: our live objects, destroyed once (nulled after).
        unsafe {
            let saved = egl.save();
            if saved.context == self.context {
                (egl.make_current)(self.display, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            }
            (egl.destroy_surface)(self.display, self.surface);
            (egl.destroy_context)(self.display, self.context);
            (egl.window_destroy)(self.window);
            if saved.context != self.context {
                saved.restore();
            }
        }
        self.surface = std::ptr::null_mut();
        self.context = std::ptr::null_mut();
        self.window = std::ptr::null_mut();
    }
}

/// The area under the webview in the window surface's coordinates.
pub fn geometry(area: &impl IsA<gtk::Widget>) -> Option<Geometry> {
    let toplevel = area.toplevel()?;
    let (x, y) = area.translate_coordinates(&toplevel, 0, 0)?;
    let a = area.allocation();
    Some(Geometry { x, y, w: a.width(), h: a.height(), scale: area.scale_factor() })
}
