//! macOS backend of `embed`: a plain NSView under the WKWebView, drawn into
//! by libmpv's render API through an NSOpenGLContext attached to it (the
//! render-API route; mpv's own `wid` embedding shows a black picture under
//! a web view). The WKWebView stops drawing its background, so the page is
//! see-through where it has no background of its own. Main thread only,
//! except `video_options`/`installed`.

use std::cell::RefCell;
use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use libloading::Library;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::msg_send;
use objc2_foundation::{NSNumber, NSRect, NSString};

use super::{Arc, AppError, Mpv, Result, post_main};
use crate::player::libmpv::Render;

struct View {
    video: Retained<AnyObject>,
    gl: RefCell<Option<Gl>>,
}

struct Gl {
    ctx: Retained<AnyObject>,
    render: Render,
}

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
    // SAFETY: plain AppKit calls on the main thread with matching types.
    unsafe {
        let parent: Option<Retained<AnyObject>> = msg_send![web, superview];
        let parent = parent.ok_or_else(|| err("the web view has no parent view"))?;
        let bounds: NSRect = msg_send![&*parent, bounds];
        let alloc: Allocated<AnyObject> = msg_send![class(c"NSView")?, alloc];
        let video: Retained<AnyObject> = msg_send![alloc, initWithFrame: bounds];
        // NSViewWidthSizable | NSViewHeightSizable: follows the window.
        let _: () = msg_send![&*video, setAutoresizingMask: 18usize];
        let _: () = msg_send![&*video, setWantsBestResolutionOpenGLSurface: true];
        let _: () = msg_send![&*video, setHidden: true];
        // NSWindowBelow (-1): under the web view.
        let _: () = msg_send![&*parent, addSubview: &*video, positioned: -1isize, relativeTo: web];
        let key = NSString::from_str("drawsBackground");
        let no = NSNumber::new_bool(false);
        let _: () = msg_send![web, setValue: &*no, forKey: &*key];
        VIEW.with(|v| *v.borrow_mut() = Some(View { video, gl: RefCell::new(None) }));
    }
    INSTALLED.store(true, Ordering::SeqCst);
    Ok(())
}

/// Show the video view and start drawing `mpv` into it.
pub fn attach_main(mpv: Arc<Mpv>) -> Result<()> {
    VIEW.with(|v| {
        let v = v.borrow();
        let view = v.as_ref().ok_or_else(|| AppError::Player("embedded video isn't set up".into()))?;
        if view.gl.borrow().is_some() {
            return Ok(()); // already attached (next episode)
        }
        // SAFETY: AppKit/OpenGL calls on the main thread with matching types.
        let ctx = unsafe {
            let _: () = msg_send![&*view.video, setHidden: false];
            let ctx = new_context(true)?;
            let _: () = msg_send![&*ctx, setView: &*view.video];
            let _: () = msg_send![&*ctx, makeCurrentContext];
            ctx
        };
        // SAFETY: the context is current; get_proc_address resolves GL
        // functions from the system OpenGL framework.
        let render = unsafe { Render::new(mpv, get_proc_address, None) };
        let mut render = match render {
            Ok(r) => r,
            Err(e) => {
                // SAFETY: as above.
                unsafe {
                    let _: () = msg_send![&*ctx, clearDrawable];
                    let _: () = msg_send![&*view.video, setHidden: true];
                }
                return Err(e);
            }
        };
        render.on_update(Box::new(|| post_main(draw)));
        *view.gl.borrow_mut() = Some(Gl { ctx, render });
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
        // SAFETY: main thread; the renderer is freed with its context current.
        unsafe {
            if let Some(Gl { ctx, render }) = gl {
                let _: () = msg_send![&*ctx, makeCurrentContext];
                drop(render);
                let _: () = msg_send![&*ctx, clearDrawable];
                let _: () = msg_send![class(c"NSOpenGLContext").expect("AppKit"), clearCurrentContext];
            }
            let _: () = msg_send![&*view.video, setHidden: true];
        }
    });
}

/// Draw the current frame (mpv asked, or the window was resized).
pub fn draw() {
    VIEW.with(|v| {
        let v = v.borrow();
        let Some(view) = v.as_ref() else { return };
        let Ok(gl) = view.gl.try_borrow() else { return };
        let Some(gl) = gl.as_ref() else { return };
        // SAFETY: main thread, live objects, the context is ours.
        unsafe {
            let _: () = msg_send![&*gl.ctx, makeCurrentContext];
            let _: () = msg_send![&*gl.ctx, update];
            let bounds: NSRect = msg_send![&*view.video, bounds];
            let px: NSRect = msg_send![&*view.video, convertRectToBacking: bounds];
            gl.render.wants_frame(); // acknowledges the update
            gl.render.draw(0, px.size.width as i32, px.size.height as i32, true);
            let _: () = msg_send![&*gl.ctx, flushBuffer];
        }
    });
}

// NSOpenGLPixelFormatAttribute values (NSOpenGL.h).
const PFA_DOUBLE_BUFFER: u32 = 5;
const PFA_ACCELERATED: u32 = 73;
const PFA_ALLOW_OFFLINE_RENDERERS: u32 = 96;
const PFA_OPENGL_PROFILE: u32 = 99;
const PROFILE_3_2_CORE: u32 = 0x3200;

/// An OpenGL 3.2 core context (double-buffered for a view).
///
/// # Safety
/// AppKit's OpenGL classes; any thread for an offscreen context.
unsafe fn new_context(double_buffer: bool) -> Result<Retained<AnyObject>> {
    // Hardware first; then whatever renderer the system has (virtual
    // machines may offer no "accelerated" one).
    let mut format = None;
    for accelerated in [true, false] {
        let mut attrs = vec![PFA_OPENGL_PROFILE, PROFILE_3_2_CORE, PFA_ALLOW_OFFLINE_RENDERERS];
        if accelerated {
            attrs.push(PFA_ACCELERATED);
        }
        if double_buffer {
            attrs.push(PFA_DOUBLE_BUFFER);
        }
        attrs.push(0);
        // SAFETY: the attribute list is zero-terminated and outlives the call.
        format = unsafe {
            let alloc: Allocated<AnyObject> = msg_send![class(c"NSOpenGLPixelFormat")?, alloc];
            msg_send![alloc, initWithAttributes: attrs.as_ptr()]
        };
        if format.is_some() {
            break;
        }
    }
    let format: Retained<AnyObject> = format.ok_or_else(|| AppError::Player("no OpenGL pixel format".into()))?;
    // SAFETY: a valid pixel format; nil share context.
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class(c"NSOpenGLContext")?, alloc];
        let none: Option<&AnyObject> = None;
        let ctx: Option<Retained<AnyObject>> = msg_send![alloc, initWithFormat: &*format, shareContext: none];
        ctx.ok_or_else(|| AppError::Player("no OpenGL context".into()))
    }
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
        let p = gl_symbol(name);
        assert!(!p.is_null(), "no {name:?}");
        // SAFETY: T is the matching function pointer type.
        unsafe { std::mem::transmute_copy(&p) }
    }

    /// libmpv renders a magenta clip through the render API into an
    /// offscreen OpenGL framebuffer, like the app's video view. Needs the
    /// bundled libmpv (`JELLYRUST_LIBMPV`): `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs libmpv"]
    fn libmpv_renders_through_opengl() {
        const W: i32 = 320;
        const H: i32 = 240;
        // SAFETY: an offscreen context, current on this thread for the test.
        let ctx = unsafe { new_context(false) }.unwrap();
        let _: () = unsafe { msg_send![&*ctx, makeCurrentContext] };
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
