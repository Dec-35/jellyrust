//! macOS backend of `embed`: a plain NSView under the WKWebView, hosting a
//! CAOpenGLLayer that libmpv's render API draws into (the route of mpv's
//! own cocoa-cb output; mpv's `wid` embedding shows a black picture under a
//! web view). The WKWebView stops drawing its background, so the page is
//! see-through where it has no background of its own.
//!
//! HDR: the layer's OpenGL context is half-float when the system has one.
//! For PQ or HLG video on a screen with EDR headroom, the layer is tagged
//! ITU-R BT.2100 PQ and asks for extended dynamic range, and mpv renders
//! PQ / BT.2020 for macOS to map to the screen. Otherwise mpv tone-maps to
//! SDR. Main thread only, except `video_options`/`installed`.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use libloading::Library;
use objc2::encode::{Encode, Encoding};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
use objc2::{msg_send, sel};
use objc2_foundation::{NSNumber, NSRect, NSString};
use serde_json::json;

use super::{Arc, AppError, Mpv, Result, post_main};
use crate::player::libmpv::Render;

type CglPixelFormat = *mut c_void;
type CglContext = *mut c_void;

struct View {
    video: Retained<AnyObject>,
    layer: Retained<AnyObject>,
    gl: RefCell<Option<Gl>>,
}

/// While playing: mpv's renderer, and whether the layer is in HDR.
struct Gl {
    mpv: Arc<Mpv>,
    render: Render,
    hdr: Cell<bool>,
}

/// The layer's OpenGL pixel format and context, made once.
#[derive(Clone, Copy)]
struct Cgl {
    pf: CglPixelFormat,
    ctx: CglContext,
    /// Bits per colour component: 16 (half float) or 8.
    depth: c_int,
}

// SAFETY: CGL objects are reference-counted C objects, usable from any
// thread; we only touch them on the main thread anyway.
unsafe impl Send for Cgl {}
unsafe impl Sync for Cgl {}

static CGL: OnceLock<Cgl> = OnceLock::new();

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

static INSTALLED: AtomicBool = AtomicBool::new(false);

pub fn installed() -> bool {
    INSTALLED.load(Ordering::SeqCst)
}

/// mpv renders for us through the render API.
pub fn video_options() -> Vec<(&'static str, String)> {
    vec![("vo", "libmpv".into())]
}

fn class(name: &CStr) -> Result<&'static AnyClass> {
    AnyClass::get(name).ok_or_else(|| AppError::Player(format!("no {name:?} class")))
}

/// Put the video view under `web` (the WKWebView) and make the page
/// see-through.
///
/// # Safety
/// Main thread; `web` is the window's live WKWebView.
pub unsafe fn setup(web: *mut c_void) -> Result<()> {
    let err = |what: &str| AppError::Player(format!("embedded video setup: {what}"));
    // SAFETY: caller's contract.
    let web: &AnyObject = unsafe { (web as *const AnyObject).as_ref() }.ok_or_else(|| err("no web view"))?;
    if CGL.get().is_none() {
        let _ = CGL.set(new_context()?);
    }
    let cgl = *CGL.get().expect("set above");
    eprintln!("[embed] OpenGL layer, {} bits per component", cgl.depth);
    let layer = new_layer(cgl.depth)?;
    // SAFETY: plain AppKit calls on the main thread with matching types.
    unsafe {
        let parent: Option<Retained<AnyObject>> = msg_send![web, superview];
        let parent = parent.ok_or_else(|| err("the web view has no parent view"))?;
        let bounds: NSRect = msg_send![&*parent, bounds];
        let alloc: Allocated<AnyObject> = msg_send![class(c"NSView")?, alloc];
        let video: Retained<AnyObject> = msg_send![alloc, initWithFrame: bounds];
        // NSViewWidthSizable | NSViewHeightSizable: follows the window.
        let _: () = msg_send![&*video, setAutoresizingMask: 18usize];
        // Layer-hosting: the layer first, then wantsLayer.
        let _: () = msg_send![&*video, setLayer: &*layer];
        let _: () = msg_send![&*video, setWantsLayer: true];
        let _: () = msg_send![&*video, setHidden: true];
        // NSWindowBelow (-1): under the web view.
        let _: () = msg_send![&*parent, addSubview: &*video, positioned: -1isize, relativeTo: web];
        let key = NSString::from_str("drawsBackground");
        let no = NSNumber::new_bool(false);
        let _: () = msg_send![web, setValue: &*no, forKey: &*key];
        VIEW.with(|v| *v.borrow_mut() = Some(View { video, layer, gl: RefCell::new(None) }));
    }
    INSTALLED.store(true, Ordering::SeqCst);
    Ok(())
}

/// Show the video view and start drawing `mpv` into it.
pub fn attach_main(mpv: Arc<Mpv>) -> Result<()> {
    let cgl = *CGL.get().ok_or_else(|| AppError::Player("embedded video isn't set up".into()))?;
    let api = cgl_api().ok_or_else(|| AppError::Player("no OpenGL".into()))?;
    VIEW.with(|v| {
        let v = v.borrow();
        let view = v.as_ref().ok_or_else(|| AppError::Player("embedded video isn't set up".into()))?;
        if view.gl.borrow().is_some() {
            return Ok(()); // already attached (next episode)
        }
        // SAFETY: our context; the layer draws with the same one.
        unsafe { (api.set_current)(cgl.ctx) };
        // SAFETY: the context is current; get_proc_address resolves GL
        // functions from the system OpenGL framework.
        let mut render = match unsafe { Render::new(mpv.clone(), get_proc_address, None) } {
            Ok(r) => r,
            Err(e) => {
                // SAFETY: as above.
                unsafe { (api.set_current)(std::ptr::null_mut()) };
                return Err(e);
            }
        };
        render.set_depth(cgl.depth);
        render.on_update(Box::new(|| post_main(draw)));
        *view.gl.borrow_mut() = Some(Gl { mpv, render, hdr: Cell::new(false) });
        // SAFETY: AppKit call on the main thread.
        let _: () = unsafe { msg_send![&*view.video, setHidden: false] };
        Ok(())
    })?;
    draw();
    Ok(())
}

/// Stop drawing, free the renderer (before mpv is destroyed) and hide the
/// video view.
pub fn detach_main() {
    VIEW.with(|v| {
        let v = v.borrow();
        let Some(view) = v.as_ref() else { return };
        let gl = view.gl.borrow_mut().take();
        if let (Some(Gl { render, hdr, .. }), Some(cgl), Some(api)) = (gl, CGL.get(), cgl_api()) {
            if hdr.get() {
                layer_hdr(&view.layer, false);
            }
            // SAFETY: the renderer is freed with its context current.
            unsafe {
                (api.set_current)(cgl.ctx);
                drop(render);
                (api.set_current)(std::ptr::null_mut());
            }
        }
        // SAFETY: AppKit call on the main thread.
        let _: () = unsafe { msg_send![&*view.video, setHidden: true] };
    });
}

/// Redraw (mpv has a new frame, or the window was resized): the layer asks
/// for the frame in `draw_in`.
pub fn draw() {
    VIEW.with(|v| {
        let v = v.borrow();
        let Some(view) = v.as_ref() else { return };
        // SAFETY: AppKit/Core Animation calls on the main thread.
        unsafe {
            let window: Option<Retained<AnyObject>> = msg_send![&*view.video, window];
            if let Some(w) = window {
                let scale: f64 = msg_send![&*w, backingScaleFactor];
                let _: () = msg_send![&*view.layer, setContentsScale: scale];
            }
            let _: () = msg_send![&*view.layer, setNeedsDisplay];
        }
    });
}

/// The video's transfer function changed (mpv `video-params/gamma`).
pub fn video_gamma(gamma: &str) {
    let hdr = matches!(gamma, "pq" | "hlg");
    post_main(move || set_hdr(hdr));
}

/// Put the layer and mpv in HDR (PQ / BT.2020) when the video is HDR and
/// the screen can show it, in SDR otherwise.
fn set_hdr(video_hdr: bool) {
    let deep = CGL.get().is_some_and(|c| c.depth > 8);
    VIEW.with(|v| {
        let v = v.borrow();
        let Some(view) = v.as_ref() else { return };
        let gl = view.gl.borrow();
        let Some(gl) = gl.as_ref() else { return };
        let on = video_hdr && deep && edr_screen(&view.video);
        if gl.hdr.replace(on) == on {
            return;
        }
        layer_hdr(&view.layer, on);
        let (trc, prim) = if on { ("pq", "bt.2020") } else { ("auto", "auto") };
        let _ = gl.mpv.set_property("target-trc", &json!(trc));
        let _ = gl.mpv.set_property("target-prim", &json!(prim));
        eprintln!("[embed] HDR output {}", if on { "on" } else { "off" });
    });
    draw();
}

/// Whether the screen showing `view` has headroom above SDR white (EDR).
fn edr_screen(view: &AnyObject) -> bool {
    // SAFETY: AppKit calls on the main thread; the selector is checked.
    unsafe {
        let window: Option<Retained<AnyObject>> = msg_send![view, window];
        let Some(window) = window else { return false };
        let screen: Option<Retained<AnyObject>> = msg_send![&*window, screen];
        let Some(screen) = screen else { return false };
        let sel = sel!(maximumPotentialExtendedDynamicRangeColorComponentValue);
        let can: bool = msg_send![&*screen, respondsToSelector: sel];
        if !can {
            return false;
        }
        let headroom: f64 = msg_send![&*screen, maximumPotentialExtendedDynamicRangeColorComponentValue];
        headroom > 1.0
    }
}

/// `CGColorSpaceRef`, as Core Animation's `colorspace` property takes it.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct ColorSpace(*const c_void);

// SAFETY: a pointer to the opaque CGColorSpace struct.
unsafe impl Encode for ColorSpace {
    const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("CGColorSpace", &[]));
}

/// Tag the layer BT.2100 PQ with extended dynamic range, or back to the
/// default (the screen's colour space, SDR).
fn layer_hdr(layer: &AnyObject, on: bool) {
    let cs = if on { pq_colorspace() } else { std::ptr::null() };
    if on && cs.is_null() {
        return;
    }
    // SAFETY: Core Animation calls on the main thread; the colour space is
    // a live CGColorSpaceRef (kept for the app's life) or NULL.
    unsafe {
        let _: () = msg_send![layer, setColorspace: ColorSpace(cs)];
        let sel = sel!(setWantsExtendedDynamicRangeContent:);
        let can: bool = msg_send![layer, respondsToSelector: sel];
        if can {
            let _: () = msg_send![layer, setWantsExtendedDynamicRangeContent: on];
        }
    }
}

/// CGColorSpaceCreateWithName(kCGColorSpaceITUR_2100_PQ), made once.
fn pq_colorspace() -> *const c_void {
    static CS: OnceLock<usize> = OnceLock::new();
    *CS.get_or_init(|| {
        // SAFETY: the system CoreGraphics framework; the name constant is a
        // CFStringRef, the function returns a +1 CGColorSpaceRef we keep.
        unsafe {
            let Ok(lib) = Library::new("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics") else { return 0 };
            let name = lib.get::<*const *const c_void>(b"kCGColorSpaceITUR_2100_PQ\0").map(|s| *s);
            let create = lib.get::<unsafe extern "C" fn(*const c_void) -> *const c_void>(b"CGColorSpaceCreateWithName\0").map(|s| *s);
            let cs = match (name, create) {
                (Ok(name), Ok(create)) if !name.is_null() => create(*name) as usize,
                _ => 0,
            };
            std::mem::forget(lib);
            cs
        }
    }) as *const c_void
}

/// Our CAOpenGLLayer, set to draw on the main thread when asked.
fn new_layer(depth: c_int) -> Result<Retained<AnyObject>> {
    // SAFETY: Core Animation calls on the main thread with matching types.
    unsafe {
        let layer: Retained<AnyObject> = msg_send![layer_class()?, new];
        let _: () = msg_send![&*layer, setAsynchronous: false];
        let _: () = msg_send![&*layer, setNeedsDisplayOnBoundsChange: true];
        // kCALayerWidthSizable | kCALayerHeightSizable
        let _: () = msg_send![&*layer, setAutoresizingMask: 18u32];
        if depth > 8 {
            if let Some(format) = quartz_string(c"kCAContentsFormatRGBA16Float") {
                let _: () = msg_send![&*layer, setContentsFormat: format];
            }
        }
        Ok(layer)
    }
}

/// An `NSString *const` exported by QuartzCore.
fn quartz_string(name: &CStr) -> Option<&'static AnyObject> {
    static QC: OnceLock<Option<Library>> = OnceLock::new();
    let lib = QC
        .get_or_init(|| {
            // SAFETY: the system QuartzCore framework.
            unsafe { Library::new("/System/Library/Frameworks/QuartzCore.framework/QuartzCore") }.ok()
        })
        .as_ref()?;
    // SAFETY: the symbol is a constant NSString pointer, alive forever.
    unsafe {
        let p = *lib.get::<*const *const AnyObject>(name.to_bytes_with_nul()).ok()?;
        p.as_ref().and_then(|s| s.as_ref())
    }
}

/// JellyRustVideoLayer: a CAOpenGLLayer on our context, drawn by mpv.
fn layer_class() -> Result<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    let cls = CLASS.get_or_init(|| {
        let sup = AnyClass::get(c"CAOpenGLLayer")?;
        let mut b = ClassBuilder::new(c"JellyRustVideoLayer", sup)?;
        // SAFETY: the signatures match CAOpenGLLayer's methods.
        unsafe {
            b.add_method(
                sel!(copyCGLPixelFormatForDisplayMask:),
                copy_pixel_format as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, u32) -> CglPixelFormat,
            );
            b.add_method(
                sel!(copyCGLContextForPixelFormat:),
                copy_context as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, CglPixelFormat) -> CglContext,
            );
            b.add_method(
                sel!(canDrawInCGLContext:pixelFormat:forLayerTime:displayTime:),
                can_draw as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, CglContext, CglPixelFormat, f64, *const c_void) -> Bool,
            );
            b.add_method(
                sel!(drawInCGLContext:pixelFormat:forLayerTime:displayTime:),
                draw_in as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, CglContext, CglPixelFormat, f64, *const c_void),
            );
        }
        Some(b.register())
    });
    cls.ok_or_else(|| AppError::Player("no video layer class".into()))
}

unsafe extern "C-unwind" fn copy_pixel_format(_this: *mut AnyObject, _cmd: Sel, _mask: u32) -> CglPixelFormat {
    match (CGL.get(), cgl_api()) {
        // SAFETY: a live pixel format; the caller owns the +1 reference.
        (Some(c), Some(api)) => unsafe { (api.retain_pixel_format)(c.pf) },
        _ => std::ptr::null_mut(),
    }
}

unsafe extern "C-unwind" fn copy_context(_this: *mut AnyObject, _cmd: Sel, _pf: CglPixelFormat) -> CglContext {
    match (CGL.get(), cgl_api()) {
        // SAFETY: a live context; the caller owns the +1 reference.
        (Some(c), Some(api)) => unsafe { (api.retain_context)(c.ctx) },
        _ => std::ptr::null_mut(),
    }
}

unsafe extern "C-unwind" fn can_draw(_this: *mut AnyObject, _cmd: Sel, _ctx: CglContext, _pf: CglPixelFormat, _t: f64, _ts: *const c_void) -> Bool {
    let playing = VIEW.with(|v| {
        v.try_borrow().is_ok_and(|v| v.as_ref().is_some_and(|view| view.gl.try_borrow().is_ok_and(|g| g.is_some())))
    });
    Bool::new(playing)
}

type DrawFn = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, CglContext, CglPixelFormat, f64, *const c_void);

unsafe extern "C-unwind" fn draw_in(this: *mut AnyObject, cmd: Sel, ctx: CglContext, pf: CglPixelFormat, t: f64, ts: *const c_void) {
    if let Some(api) = cgl_api() {
        // SAFETY: the layer hands us its (our) context to draw with.
        unsafe { (api.set_current)(ctx) };
    }
    // The layer's framebuffer and size.
    let (mut fbo, mut viewport) = (0 as c_int, [0 as c_int; 4]);
    let get: Option<unsafe extern "C" fn(u32, *mut c_int)> = gl_fn(c"glGetIntegerv");
    if let Some(get) = get {
        // SAFETY: GL calls with the context current.
        unsafe {
            get(0x8CA6, &mut fbo); // DRAW_FRAMEBUFFER_BINDING
            get(0x0BA2, viewport.as_mut_ptr()); // VIEWPORT
        }
    }
    let (mut w, mut h) = (viewport[2], viewport[3]);
    if w == 0 || h == 0 {
        // SAFETY: `this` is the live layer.
        unsafe {
            let bounds: NSRect = msg_send![&*this, bounds];
            let scale: f64 = msg_send![&*this, contentsScale];
            (w, h) = ((bounds.size.width * scale) as c_int, (bounds.size.height * scale) as c_int);
        }
    }
    VIEW.with(|v| {
        let Ok(v) = v.try_borrow() else { return };
        let Some(view) = v.as_ref() else { return };
        let Ok(gl) = view.gl.try_borrow() else { return };
        if let Some(gl) = gl.as_ref() {
            gl.render.wants_frame(); // acknowledges the update
            gl.render.draw(fbo, w, h, true);
        }
    });
    // CAOpenGLLayer's own drawing flushes the context.
    let sup = AnyClass::get(c"CAOpenGLLayer").and_then(|c| c.instance_method(cmd));
    if let Some(m) = sup {
        // SAFETY: the superclass implementation of this very method.
        unsafe {
            let f: DrawFn = std::mem::transmute(m.implementation());
            f(this, cmd, ctx, pf, t, ts);
        }
    }
}

// CGLPixelFormatAttribute values (CGLTypes.h).
const PFA_DOUBLE_BUFFER: u32 = 5;
const PFA_COLOR_SIZE: u32 = 8;
const PFA_COLOR_FLOAT: u32 = 58;
const PFA_ACCELERATED: u32 = 73;
const PFA_ALLOW_OFFLINE_RENDERERS: u32 = 96;
const PFA_OPENGL_PROFILE: u32 = 99;
const PROFILE_3_2_CORE: u32 = 0x3200;

struct CglApi {
    choose: unsafe extern "C" fn(*const u32, *mut CglPixelFormat, *mut c_int) -> c_int,
    create: unsafe extern "C" fn(CglPixelFormat, CglContext, *mut CglContext) -> c_int,
    set_current: unsafe extern "C" fn(CglContext) -> c_int,
    retain_pixel_format: unsafe extern "C" fn(CglPixelFormat) -> CglPixelFormat,
    retain_context: unsafe extern "C" fn(CglContext) -> CglContext,
}

fn cgl_api() -> Option<&'static CglApi> {
    static API: OnceLock<Option<CglApi>> = OnceLock::new();
    API.get_or_init(|| {
        Some(CglApi {
            choose: gl_fn(c"CGLChoosePixelFormat")?,
            create: gl_fn(c"CGLCreateContext")?,
            set_current: gl_fn(c"CGLSetCurrentContext")?,
            retain_pixel_format: gl_fn(c"CGLRetainPixelFormat")?,
            retain_context: gl_fn(c"CGLRetainContext")?,
        })
    })
    .as_ref()
}

/// An OpenGL 3.2 core context: half-float colour when there is one (HDR),
/// 8-bit otherwise; hardware first, then whatever renderer the system has
/// (virtual machines may offer no "accelerated" one).
fn new_context() -> Result<Cgl> {
    let api = cgl_api().ok_or_else(|| AppError::Player("no OpenGL".into()))?;
    for (float, accelerated) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut attrs = vec![PFA_OPENGL_PROFILE, PROFILE_3_2_CORE, PFA_ALLOW_OFFLINE_RENDERERS, PFA_DOUBLE_BUFFER];
        if accelerated {
            attrs.push(PFA_ACCELERATED);
        }
        if float {
            attrs.extend([PFA_COLOR_SIZE, 64, PFA_COLOR_FLOAT]);
        }
        attrs.push(0);
        let (mut pf, mut n, mut ctx) = (std::ptr::null_mut(), 0, std::ptr::null_mut());
        // SAFETY: the attribute list is zero-terminated and outlives the
        // call; out-pointers are valid.
        unsafe {
            if (api.choose)(attrs.as_ptr(), &mut pf, &mut n) != 0 || pf.is_null() {
                continue;
            }
            if (api.create)(pf, std::ptr::null_mut(), &mut ctx) != 0 || ctx.is_null() {
                continue;
            }
        }
        return Ok(Cgl { pf, ctx, depth: if float { 16 } else { 8 } });
    }
    Err(AppError::Player("no OpenGL pixel format".into()))
}

fn opengl() -> Option<&'static Library> {
    static GL: OnceLock<Option<Library>> = OnceLock::new();
    GL.get_or_init(|| {
        // SAFETY: the system OpenGL framework.
        unsafe { Library::new("/System/Library/Frameworks/OpenGL.framework/OpenGL") }.ok()
    })
    .as_ref()
}

fn gl_symbol(name: &CStr) -> *mut c_void {
    let Some(lib) = opengl() else { return std::ptr::null_mut() };
    // SAFETY: looking up a symbol by its NUL-terminated name.
    unsafe { lib.get::<*mut c_void>(name.to_bytes_with_nul()) }.map(|s| *s).unwrap_or(std::ptr::null_mut())
}

/// An OpenGL framework function as `T` (a matching fn pointer type).
fn gl_fn<T: Copy>(name: &CStr) -> Option<T> {
    let p = gl_symbol(name);
    // SAFETY: T is the function's pointer type (caller's contract).
    (!p.is_null()).then(|| unsafe { std::mem::transmute_copy(&p) })
}

unsafe extern "C" fn get_proc_address(_ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    // SAFETY: mpv passes a valid C string.
    gl_symbol(unsafe { CStr::from_ptr(name) })
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use serde_json::json;

    use super::*;

    type GenFn = unsafe extern "C" fn(i32, *mut u32);
    type BindFn = unsafe extern "C" fn(u32, u32);
    type TexImage = unsafe extern "C" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    type FbTexture = unsafe extern "C" fn(u32, u32, u32, u32, i32);
    type ReadPixels = unsafe extern "C" fn(i32, i32, i32, i32, u32, u32, *mut c_void);

    fn f<T: Copy>(name: &CStr) -> T {
        gl_fn(name).unwrap_or_else(|| panic!("no {name:?}"))
    }

    /// The app's layer context is made (half-float where the system has
    /// one) and the layer class registers.
    #[test]
    fn makes_the_layer_context() {
        let cgl = new_context().unwrap();
        assert!(cgl.depth == 16 || cgl.depth == 8);
        assert!(layer_class().is_ok());
    }

    /// libmpv renders a magenta clip through the render API into an
    /// offscreen OpenGL framebuffer, on the app's kind of context. Needs the
    /// bundled libmpv (`JELLYRUST_LIBMPV`): `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs libmpv"]
    fn libmpv_renders_through_opengl() {
        const W: i32 = 320;
        const H: i32 = 240;
        let cgl = new_context().unwrap();
        // SAFETY: our context, current on this thread for the test.
        unsafe { (cgl_api().unwrap().set_current)(cgl.ctx) };
        let (gen_fb, bind_fb): (GenFn, BindFn) = (f(c"glGenFramebuffers"), f(c"glBindFramebuffer"));
        let (gen_tex, bind_tex): (GenFn, BindFn) = (f(c"glGenTextures"), f(c"glBindTexture"));
        let (tex_image, fb_tex): (TexImage, FbTexture) = (f(c"glTexImage2D"), f(c"glFramebufferTexture2D"));
        let read: ReadPixels = f(c"glReadPixels");
        let (mut fbo, mut tex) = (0u32, 0u32);
        // SAFETY: GL calls with the context current.
        unsafe {
            gen_tex(1, &mut tex);
            bind_tex(0x0DE1, tex); // TEXTURE_2D
            tex_image(0x0DE1, 0, 0x8058, W, H, 0, 0x1908, 0x1401, std::ptr::null()); // RGBA8, RGBA, UNSIGNED_BYTE
            gen_fb(1, &mut fbo);
            bind_fb(0x8D40, fbo); // FRAMEBUFFER
            fb_tex(0x8D40, 0x8CE0, 0x0DE1, tex, 0); // COLOR_ATTACHMENT0
        }

        let mpv = Mpv::new(&[("config", "no"), ("load-scripts", "no")], &[("vo", "libmpv"), ("ao", "null"), ("idle", "yes")]).unwrap();
        // SAFETY: the context is current.
        let render = unsafe { Render::new(mpv.clone(), get_proc_address, None) }.unwrap();
        // mpv's events, for the log if nothing shows.
        let events = {
            let mpv = mpv.clone();
            std::thread::spawn(move || {
                while let Some(v) = mpv.next_event() {
                    eprintln!("[mpv] {v}");
                }
            })
        };
        mpv.command(&json!(["loadfile", "av://lavfi:color=c=0xFF00FF:s=320x240:d=10"])).unwrap();

        let finish: unsafe extern "C" fn() = f(c"glFinish");
        let deadline = Instant::now() + Duration::from_secs(20);
        let (mut pixel, mut frames) = ([0u8; 4], 0);
        while Instant::now() < deadline {
            // Draw every pass: the current frame, or black before the first.
            frames += render.wants_frame() as u32;
            render.draw(fbo as i32, W, H, false);
            // SAFETY: GL calls with the context current; mpv may have left
            // another framebuffer bound, so read from ours.
            unsafe {
                finish();
                bind_fb(0x8D40, fbo);
                read(W / 2, H / 2, 1, 1, 0x1908, 0x1401, pixel.as_mut_ptr().cast());
            }
            if pixel[0] > 200 && pixel[1] < 60 && pixel[2] > 200 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(render);
        mpv.command(&json!(["quit"])).unwrap();
        let _ = events.join();
        assert!(
            pixel[0] > 200 && pixel[1] < 60 && pixel[2] > 200,
            "rendered {pixel:?} after {frames} new frames, expected magenta"
        );
    }
}
