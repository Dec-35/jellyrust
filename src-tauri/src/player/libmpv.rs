//! In-process mpv through libmpv's C API, loaded at runtime (no link-time
//! dependency, so host builds and tests don't need libmpv; the Flatpak ships
//! it next to the mpv binary).
//!
//! Commands and events cross this boundary as the same JSON values mpv's
//! IPC uses, so the rest of the player code doesn't care which transport
//! it talks to. Only the handful of entry points the app needs are bound.
//! The render API is only used where the app draws the video itself
//! (Linux, macOS); on Windows mpv draws into a window it is given.
#![cfg_attr(windows, allow(dead_code))]

use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
use std::sync::{Arc, OnceLock};

use libloading::Library;
use serde_json::{Map, Value, json};

use crate::error::{AppError, Result};

// ---------- C types (mpv/client.h, mpv/render.h, mpv/render_gl.h) ----------

#[repr(C)]
pub struct MpvHandle {
    _p: [u8; 0],
}
#[repr(C)]
pub struct MpvRenderContext {
    _p: [u8; 0],
}

const FORMAT_NONE: c_int = 0;
const FORMAT_STRING: c_int = 1;
const FORMAT_FLAG: c_int = 3;
const FORMAT_INT64: c_int = 4;
const FORMAT_DOUBLE: c_int = 5;
const FORMAT_NODE: c_int = 6;
const FORMAT_NODE_ARRAY: c_int = 7;
const FORMAT_NODE_MAP: c_int = 8;

const EVENT_NONE: c_int = 0;
const EVENT_SHUTDOWN: c_int = 1;
const EVENT_END_FILE: c_int = 7;
const EVENT_FILE_LOADED: c_int = 8;
const EVENT_CLIENT_MESSAGE: c_int = 16;
const EVENT_PROPERTY_CHANGE: c_int = 22;

#[repr(C)]
union NodeU {
    string: *mut c_char,
    flag: c_int,
    int64: i64,
    double_: c_double,
    list: *mut NodeList,
}

#[repr(C)]
struct Node {
    u: NodeU,
    format: c_int,
}

#[repr(C)]
struct NodeList {
    num: c_int,
    values: *mut Node,
    keys: *mut *mut c_char,
}

#[repr(C)]
struct Event {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct EventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct EventEndFile {
    reason: c_int,
    error: c_int,
}

#[repr(C)]
struct EventClientMessage {
    num_args: c_int,
    args: *mut *const c_char,
}

#[repr(C)]
pub struct RenderParam {
    pub kind: c_int,
    pub data: *mut c_void,
}

pub const RENDER_PARAM_INVALID: c_int = 0;
pub const RENDER_PARAM_API_TYPE: c_int = 1;
pub const RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const RENDER_PARAM_FLIP_Y: c_int = 4;
pub const RENDER_PARAM_DEPTH: c_int = 5;
pub const RENDER_PARAM_X11_DISPLAY: c_int = 8;
pub const RENDER_PARAM_WL_DISPLAY: c_int = 9;
pub const RENDER_PARAM_ADVANCED_CONTROL: c_int = 10;
pub const RENDER_UPDATE_FRAME: u64 = 1;

pub type GetProcAddress = unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void;

#[repr(C)]
pub struct OpenGlInitParams {
    pub get_proc_address: GetProcAddress,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct OpenGlFbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

type Callback = unsafe extern "C" fn(*mut c_void);

/// The libmpv entry points we use.
pub struct Api {
    _lib: Library,
    create: unsafe extern "C" fn() -> *mut MpvHandle,
    initialize: unsafe extern "C" fn(*mut MpvHandle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(*mut MpvHandle),
    set_option_string: unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int,
    command_node: unsafe extern "C" fn(*mut MpvHandle, *mut Node, *mut Node) -> c_int,
    set_property: unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int,
    free_node_contents: unsafe extern "C" fn(*mut Node),
    observe_property: unsafe extern "C" fn(*mut MpvHandle, u64, *const c_char, c_int) -> c_int,
    wait_event: unsafe extern "C" fn(*mut MpvHandle, c_double) -> *mut Event,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    client_api_version: unsafe extern "C" fn() -> u64,
    render_create: unsafe extern "C" fn(*mut *mut MpvRenderContext, *mut MpvHandle, *mut RenderParam) -> c_int,
    render_set_update_callback: unsafe extern "C" fn(*mut MpvRenderContext, Option<Callback>, *mut c_void),
    render_update: unsafe extern "C" fn(*mut MpvRenderContext) -> u64,
    render_render: unsafe extern "C" fn(*mut MpvRenderContext, *mut RenderParam) -> c_int,
    render_free: unsafe extern "C" fn(*mut MpvRenderContext),
}

#[cfg(target_os = "linux")]
const LIB_NAMES: &[&str] = &["libmpv.so.2", "libmpv.so"];
#[cfg(windows)]
const LIB_NAMES: &[&str] = &["libmpv-2.dll", "mpv-2.dll"];
#[cfg(target_os = "macos")]
const LIB_NAMES: &[&str] = &["libmpv.2.dylib", "libmpv.dylib"];

impl Api {
    fn load() -> std::result::Result<Self, String> {
        let mut errors = Vec::new();
        let lib = crate::platform::libmpv_candidates(LIB_NAMES)
            .iter()
            // SAFETY: loading libmpv runs its (well-behaved) initialisers.
            .find_map(|n| unsafe { Library::new(n) }.map_err(|e| errors.push(e.to_string())).ok())
            .ok_or_else(|| format!("libmpv not found: {}", errors.join("; ")))?;
        macro_rules! sym {
            ($name:literal) => {
                // SAFETY: the signatures above match mpv/client.h and render.h.
                *unsafe { lib.get(concat!($name, "\0").as_bytes()) }.map_err(|e| format!("{}: {e}", $name))?
            };
        }
        let api = Api {
            create: sym!("mpv_create"),
            initialize: sym!("mpv_initialize"),
            terminate_destroy: sym!("mpv_terminate_destroy"),
            set_option_string: sym!("mpv_set_option_string"),
            command_node: sym!("mpv_command_node"),
            set_property: sym!("mpv_set_property"),
            free_node_contents: sym!("mpv_free_node_contents"),
            observe_property: sym!("mpv_observe_property"),
            wait_event: sym!("mpv_wait_event"),
            error_string: sym!("mpv_error_string"),
            client_api_version: sym!("mpv_client_api_version"),
            render_create: sym!("mpv_render_context_create"),
            render_set_update_callback: sym!("mpv_render_context_set_update_callback"),
            render_update: sym!("mpv_render_context_update"),
            render_render: sym!("mpv_render_context_render"),
            render_free: sym!("mpv_render_context_free"),
            _lib: lib,
        };
        // 2.x: mpv_opengl_init_params has two fields (1.x had a third).
        // SAFETY: plain getter.
        let version = unsafe { (api.client_api_version)() };
        if version >> 16 < 2 {
            return Err(format!("libmpv client API {}.{} is too old (need 2.0)", version >> 16, version & 0xffff));
        }
        Ok(api)
    }
}

/// libmpv, loaded once per process.
pub fn api() -> std::result::Result<&'static Api, String> {
    static API: OnceLock<std::result::Result<Api, String>> = OnceLock::new();
    API.get_or_init(Api::load).as_ref().map_err(Clone::clone)
}

fn mpv_error(api: &Api, code: c_int, what: &str) -> AppError {
    // SAFETY: mpv returns a static string for any code.
    let msg = unsafe { CStr::from_ptr((api.error_string)(code)) }.to_string_lossy();
    AppError::Player(format!("{what}: {msg}"))
}

// ---------- JSON <-> mpv_node ----------

/// A `Node` tree built from JSON. Owns the strings and arrays it points to.
struct OwnedNode {
    node: Node,
    _strings: Vec<CString>,
    _lists: Vec<(Box<NodeList>, Vec<Node>, Vec<*mut c_char>)>,
}

fn to_node(v: &Value, strings: &mut Vec<CString>, lists: &mut Vec<(Box<NodeList>, Vec<Node>, Vec<*mut c_char>)>) -> Node {
    let string = |s: &str, strings: &mut Vec<CString>| {
        let c = CString::new(s.replace('\0', "")).expect("no NUL");
        let p = c.as_ptr() as *mut c_char;
        strings.push(c);
        p
    };
    match v {
        Value::Null => Node { u: NodeU { int64: 0 }, format: FORMAT_NONE },
        Value::Bool(b) => Node { u: NodeU { flag: *b as c_int }, format: FORMAT_FLAG },
        Value::Number(n) => match n.as_i64() {
            Some(i) => Node { u: NodeU { int64: i }, format: FORMAT_INT64 },
            None => Node { u: NodeU { double_: n.as_f64().unwrap_or(0.0) }, format: FORMAT_DOUBLE },
        },
        Value::String(s) => Node { u: NodeU { string: string(s, strings) }, format: FORMAT_STRING },
        Value::Array(items) => {
            let mut values: Vec<Node> = items.iter().map(|i| to_node(i, strings, lists)).collect();
            let mut list = Box::new(NodeList { num: values.len() as c_int, values: values.as_mut_ptr(), keys: std::ptr::null_mut() });
            let p: *mut NodeList = &mut *list;
            lists.push((list, values, Vec::new()));
            Node { u: NodeU { list: p }, format: FORMAT_NODE_ARRAY }
        }
        Value::Object(map) => {
            let mut values = Vec::with_capacity(map.len());
            let mut keys = Vec::with_capacity(map.len());
            for (k, val) in map {
                keys.push(string(k, strings));
                values.push(to_node(val, strings, lists));
            }
            let mut list =
                Box::new(NodeList { num: values.len() as c_int, values: values.as_mut_ptr(), keys: keys.as_mut_ptr() });
            let p: *mut NodeList = &mut *list;
            lists.push((list, values, keys));
            Node { u: NodeU { list: p }, format: FORMAT_NODE_MAP }
        }
    }
}

fn owned_node(v: &Value) -> OwnedNode {
    let (mut strings, mut lists) = (Vec::new(), Vec::new());
    let node = to_node(v, &mut strings, &mut lists);
    OwnedNode { node, _strings: strings, _lists: lists }
}

/// Read an mpv node (owned by mpv) into JSON.
///
/// # Safety
/// `n` must point to a valid node for the duration of the call.
unsafe fn from_node(n: *const Node) -> Value {
    let n = unsafe { &*n };
    unsafe {
        match n.format {
            FORMAT_STRING => Value::String(CStr::from_ptr(n.u.string).to_string_lossy().into_owned()),
            FORMAT_FLAG => Value::Bool(n.u.flag != 0),
            FORMAT_INT64 => json!(n.u.int64),
            FORMAT_DOUBLE => json!(n.u.double_),
            FORMAT_NODE_ARRAY | FORMAT_NODE_MAP if !n.u.list.is_null() => {
                let l = &*n.u.list;
                let values = std::slice::from_raw_parts(l.values, l.num.max(0) as usize);
                if n.format == FORMAT_NODE_ARRAY {
                    Value::Array(values.iter().map(|v| from_node(v)).collect())
                } else {
                    let keys = std::slice::from_raw_parts(l.keys, l.num.max(0) as usize);
                    let mut m = Map::new();
                    for (k, v) in keys.iter().zip(values) {
                        m.insert(CStr::from_ptr(*k).to_string_lossy().into_owned(), from_node(v));
                    }
                    Value::Object(m)
                }
            }
            _ => Value::Null,
        }
    }
}

const END_REASONS: [&str; 6] = ["eof", "unknown", "stop", "quit", "error", "redirect"];

/// An mpv event in the shape mpv's JSON IPC uses (`None` for the ones we
/// don't care about).
///
/// # Safety
/// `e` must be the event just returned by `mpv_wait_event`.
unsafe fn event_json(e: &Event) -> Option<Value> {
    unsafe {
        match e.event_id {
            EVENT_FILE_LOADED => Some(json!({ "event": "file-loaded" })),
            EVENT_SHUTDOWN => Some(json!({ "event": "shutdown" })),
            EVENT_END_FILE => {
                let d = &*(e.data as *const EventEndFile);
                let reason = END_REASONS.get(d.reason as usize).copied().unwrap_or("unknown");
                Some(json!({ "event": "end-file", "reason": reason }))
            }
            EVENT_CLIENT_MESSAGE => {
                let d = &*(e.data as *const EventClientMessage);
                let args: Vec<Value> = std::slice::from_raw_parts(d.args, d.num_args.max(0) as usize)
                    .iter()
                    .map(|a| Value::String(CStr::from_ptr(*a).to_string_lossy().into_owned()))
                    .collect();
                Some(json!({ "event": "client-message", "args": args }))
            }
            EVENT_PROPERTY_CHANGE => {
                let d = &*(e.data as *const EventProperty);
                let name = CStr::from_ptr(d.name).to_string_lossy().into_owned();
                let mut v = json!({ "event": "property-change", "id": e.reply_userdata, "name": name });
                if d.format == FORMAT_NODE && !d.data.is_null() {
                    v["data"] = from_node(d.data as *const Node);
                }
                Some(v)
            }
            _ => None,
        }
    }
}

// ---------- Handle ----------

/// An mpv instance. Commands may come from any thread; events are read on
/// one thread with `next_event`.
pub struct Mpv {
    api: &'static Api,
    ptr: *mut MpvHandle,
}

// SAFETY: libmpv's client API is thread-safe (render API excluded, see Render).
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

impl Mpv {
    /// Create and initialise with `options` (set before init, like the
    /// command line).
    /// Create and initialize mpv. `options` are set before initialization
    /// (where `config`, `load-scripts` and the like only work); `forced` are
    /// set after it, so they win over the user's and the bundled mpv.conf.
    pub fn new(options: &[(&str, &str)], forced: &[(&str, &str)]) -> Result<Arc<Self>> {
        let api = api().map_err(AppError::Player)?;
        // SAFETY: plain constructor; null on out-of-memory.
        let ptr = unsafe { (api.create)() };
        if ptr.is_null() {
            return Err(AppError::Player("mpv_create failed".into()));
        }
        let mpv = Arc::new(Self { api, ptr });
        let set = |options: &[(&str, &str)]| {
            for (k, v) in options {
                let (k, v) = (CString::new(*k).expect("no NUL"), CString::new(*v).expect("no NUL"));
                // SAFETY: valid handle and C strings.
                let r = unsafe { (api.set_option_string)(ptr, k.as_ptr(), v.as_ptr()) };
                if r < 0 {
                    eprintln!("[libmpv] option {k:?}={v:?}: {}", mpv_error(api, r, "set"));
                }
            }
        };
        set(options);
        // SAFETY: valid handle.
        let r = unsafe { (api.initialize)(ptr) };
        if r < 0 {
            return Err(mpv_error(api, r, "mpv_initialize"));
        }
        set(forced);
        Ok(mpv)
    }

    /// Run a command given as a JSON array (`["loadfile", url]`) or object
    /// (`{"name": "osd-overlay", ...}`), like an IPC `command`.
    pub fn command(&self, args: &Value) -> Result<()> {
        // mpv's IPC server turns `set_property` into mpv_set_property with a
        // node value; as a plain command it only takes strings.
        if let Some([cmd, Value::String(name), value]) = args.as_array().map(Vec::as_slice) {
            if cmd == "set_property" {
                return self.set_property(name, value);
            }
        }
        let mut node = owned_node(args);
        let mut result = Node { u: NodeU { int64: 0 }, format: FORMAT_NONE };
        // SAFETY: node tree lives until the call returns; result is freed below.
        let r = unsafe { (self.api.command_node)(self.ptr, &mut node.node, &mut result) };
        // SAFETY: result was filled (or left NONE) by mpv.
        unsafe { (self.api.free_node_contents)(&mut result) };
        if r < 0 {
            return Err(mpv_error(self.api, r, &format!("mpv {}", short(args))));
        }
        Ok(())
    }

    /// Set a property from any JSON value (lists, maps, numbers...).
    pub fn set_property(&self, name: &str, value: &Value) -> Result<()> {
        let c = CString::new(name).expect("no NUL");
        let mut node = owned_node(value);
        // SAFETY: node tree lives until the call returns; mpv copies it.
        let r = unsafe {
            (self.api.set_property)(self.ptr, c.as_ptr(), FORMAT_NODE, (&mut node.node as *mut Node).cast())
        };
        if r < 0 {
            return Err(mpv_error(self.api, r, &format!("mpv set {name}")));
        }
        Ok(())
    }

    pub fn observe(&self, id: u64, name: &str) -> Result<()> {
        let c = CString::new(name).expect("no NUL");
        // SAFETY: valid handle and C string.
        let r = unsafe { (self.api.observe_property)(self.ptr, id, c.as_ptr(), FORMAT_NODE) };
        if r < 0 { Err(mpv_error(self.api, r, name)) } else { Ok(()) }
    }

    /// Block for the next interesting event, as IPC-style JSON. Returns
    /// `None` after shutdown.
    pub fn next_event(&self) -> Option<Value> {
        loop {
            // SAFETY: valid handle; the event stays valid until the next call.
            let e = unsafe { &*(self.api.wait_event)(self.ptr, -1.0) };
            if e.event_id == EVENT_NONE {
                continue;
            }
            // SAFETY: e was just returned by mpv_wait_event.
            let v = unsafe { event_json(e) };
            if e.event_id == EVENT_SHUTDOWN {
                return None;
            }
            if let Some(v) = v {
                return Some(v);
            }
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        // SAFETY: last reference; any render context was freed before (Render
        // holds an Arc<Mpv>, so it can't outlive us).
        unsafe { (self.api.terminate_destroy)(self.ptr) };
    }
}

fn short(args: &Value) -> String {
    let s = args.to_string();
    if s.len() > 80 { format!("{}…", &s[..s.char_indices().nth(80).map_or(s.len(), |(i, _)| i)]) } else { s }
}

// ---------- Render context (OpenGL) ----------

/// mpv's OpenGL renderer. Must be created, used and dropped on the thread
/// that owns the GL context, with that context current.
pub struct Render {
    mpv: Arc<Mpv>,
    ctx: *mut MpvRenderContext,
    /// The update callback closure (a leaked `Box<UpdateFn>`), freed in Drop.
    update: *mut c_void,
    /// Bits per colour component of the target (dithering), 0 = mpv's guess.
    depth: c_int,
}

type UpdateFn = Box<dyn Fn() + Send + Sync>;

impl Render {
    /// # Safety
    /// The GL context must be current; `get_proc_address` must resolve GL
    /// functions for it. `display` is an optional (kind, pointer) pair:
    /// `RENDER_PARAM_WL_DISPLAY` / `RENDER_PARAM_X11_DISPLAY` for hwdec interop.
    pub unsafe fn new(mpv: Arc<Mpv>, get_proc_address: GetProcAddress, display: Option<(c_int, *mut c_void)>) -> Result<Self> {
        let api_type = CString::new("opengl").expect("static");
        let mut init = OpenGlInitParams { get_proc_address, get_proc_address_ctx: std::ptr::null_mut() };
        let mut advanced: c_int = 1;
        let mut params = vec![
            RenderParam { kind: RENDER_PARAM_API_TYPE, data: api_type.as_ptr() as *mut c_void },
            RenderParam { kind: RENDER_PARAM_OPENGL_INIT_PARAMS, data: &mut init as *mut _ as *mut c_void },
            RenderParam { kind: RENDER_PARAM_ADVANCED_CONTROL, data: &mut advanced as *mut _ as *mut c_void },
        ];
        if let Some((kind, ptr)) = display.filter(|(_, p)| !p.is_null()) {
            params.push(RenderParam { kind, data: ptr });
        }
        params.push(RenderParam { kind: RENDER_PARAM_INVALID, data: std::ptr::null_mut() });
        let mut ctx = std::ptr::null_mut();
        let api = mpv.api;
        // SAFETY: params are valid for the call; caller guarantees GL state.
        let r = unsafe { (api.render_create)(&mut ctx, mpv.ptr, params.as_mut_ptr()) };
        if r < 0 {
            return Err(mpv_error(api, r, "mpv_render_context_create"));
        }
        Ok(Self { mpv, ctx, update: std::ptr::null_mut(), depth: 0 })
    }

    /// `callback` runs on an mpv thread whenever a new frame may be ready;
    /// it must only schedule a redraw (no mpv calls).
    pub fn on_update(&mut self, callback: UpdateFn) {
        unsafe extern "C" fn trampoline(data: *mut c_void) {
            // SAFETY: data is the leaked Box set below, alive until Drop.
            let f = unsafe { &*(data as *const UpdateFn) };
            f();
        }
        assert!(self.update.is_null(), "update callback set twice");
        self.update = Box::into_raw(Box::new(callback)) as *mut c_void;
        // SAFETY: valid context; the closure is freed in Drop after the
        // callback is unset.
        unsafe { (self.mpv.api.render_set_update_callback)(self.ctx, Some(trampoline), self.update) };
    }

    /// Whether mpv wants a new frame drawn (call in the redraw handler).
    pub fn wants_frame(&self) -> bool {
        // SAFETY: valid context, GL thread.
        unsafe { (self.mpv.api.render_update)(self.ctx) & RENDER_UPDATE_FRAME != 0 }
    }

    /// Bits per colour component of the framebuffers drawn into (16 for
    /// float ones), for dithering; unset, mpv guesses.
    #[allow(dead_code)]
    pub fn set_depth(&mut self, bits: c_int) {
        self.depth = bits;
    }

    /// Draw the current frame into framebuffer `fbo` of `w`×`h` pixels.
    pub fn draw(&self, fbo: c_int, w: c_int, h: c_int, flip_y: bool) {
        let mut target = OpenGlFbo { fbo, w, h, internal_format: 0 };
        let mut flip: c_int = flip_y as c_int;
        let mut depth = self.depth;
        let mut params = vec![
            RenderParam { kind: RENDER_PARAM_OPENGL_FBO, data: &mut target as *mut _ as *mut c_void },
            RenderParam { kind: RENDER_PARAM_FLIP_Y, data: &mut flip as *mut _ as *mut c_void },
        ];
        if depth > 0 {
            params.push(RenderParam { kind: RENDER_PARAM_DEPTH, data: &mut depth as *mut _ as *mut c_void });
        }
        params.push(RenderParam { kind: RENDER_PARAM_INVALID, data: std::ptr::null_mut() });
        // SAFETY: valid context and params, GL context current.
        unsafe { (self.mpv.api.render_render)(self.ctx, params.as_mut_ptr()) };
    }
}

impl Drop for Render {
    fn drop(&mut self) {
        let api = self.mpv.api;
        // SAFETY: GL thread with context current (caller's contract); after
        // unsetting, mpv won't call the old callback again.
        unsafe {
            (api.render_set_update_callback)(self.ctx, None, std::ptr::null_mut());
            (api.render_free)(self.ctx);
        }
        if !self.update.is_null() {
            // SAFETY: created by Box::into_raw in on_update, no longer referenced.
            drop(unsafe { Box::from_raw(self.update as *mut UpdateFn) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The commands playback sends, against a real libmpv (needs one on the
    /// library path, e.g. inside the Flatpak): `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs libmpv"]
    fn real_libmpv_accepts_playback_commands() {
        let mpv = Mpv::new(&[("config", "no"), ("load-scripts", "no")], &[("vo", "null"), ("ao", "null"), ("idle", "yes"), ("osc", "no")]).unwrap();
        for cmd in [
            json!(["set_property", "http-header-fields", ["Authorization: MediaBrowser Client=\"x\", Token=\"y\""]]),
            json!(["set_property", "force-media-title", "Title"]),
            json!(["set_property", "start", "none"]),
            json!(["set_property", "start", "12.500"]),
            json!(["set_property", "sub-files", ["/tmp/a.srt", "/tmp/b.ass"]]),
            json!(["set_property", "sub-files", []]),
            json!(["set_property", "aid", "auto"]),
            json!(["set_property", "sid", 2]),
            json!(["set_property", "sub-delay", -0.5]),
            json!(["set_property", "sub-color", "#FFFFFF"]),
            json!(["set_property", "sub-border-size", 2.5]),
            json!(["set_property", "sub-ass-override", "force"]),
            json!(["keybind", "MBTN_LEFT", "script-message jellyrust-click"]),
            json!(["show-text", "hello", 1000]),
            json!({"name": "osd-overlay", "id": 1, "format": "ass-events", "data": "{\\an7}x", "res_x": 1920, "res_y": 1080}),
            json!(["mouse", 10, 10]),
            json!(["keypress", "SPACE"]),
            // The embedded player's controls.
            json!(["cycle", "mute"]),
            json!(["add", "volume", -5]),
            json!(["set_property", "volume", 50]),
            json!(["set_property", "mute", false]),
            json!(["set_property", "sid", "no"]),
            json!(["set_property", "aid", 1]),
        ] {
            mpv.command(&cmd).unwrap_or_else(|e| panic!("{cmd}: {e}"));
        }
        mpv.observe(1, "pause").unwrap();
        mpv.command(&json!(["quit"])).unwrap();
        while mpv.next_event().is_some() {}
    }

    #[test]
    fn json_round_trips_through_nodes() {
        let v = json!({ "name": "osd-overlay", "id": 2, "data": "x", "z": 1.5, "on": true, "list": [1, "a", null] });
        let owned = owned_node(&v);
        // SAFETY: owned keeps every pointer alive.
        let back = unsafe { from_node(&owned.node) };
        assert_eq!(back["name"], "osd-overlay");
        assert_eq!(back["id"], 2);
        assert_eq!(back["z"], 1.5);
        assert_eq!(back["on"], true);
        assert_eq!(back["list"], json!([1, "a", null]));
    }
}
