//! mpv, either as a separate window controlled over JSON IPC, or inside the
//! app window through libmpv (see `embed`). Both speak the same JSON
//! commands and events, so everything above the transport is shared.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, broadcast};

use super::keep_awake::KeepAwake;
use super::libmpv::Mpv;
use super::{ButtonKind, PlayRequest, Player, PlayerEvent, PlayerInfo, embed};
use crate::error::{AppError, Result};
use crate::platform;

#[cfg(unix)]
type IpcWriter = tokio::net::unix::OwnedWriteHalf;
#[cfg(windows)]
type IpcWriter = tokio::io::WriteHalf<tokio::net::windows::named_pipe::NamedPipeClient>;

enum Session {
    /// mpv process with its own window.
    Window { child: Child, endpoint: PathBuf, writer: IpcWriter },
    /// libmpv drawing into the app window.
    Embedded { mpv: Arc<Mpv>, events: Option<std::thread::JoinHandle<()>>, ended: Arc<AtomicBool> },
}

impl Session {
    fn embedded(&self) -> bool {
        matches!(self, Session::Embedded { .. })
    }

    fn alive(&mut self) -> bool {
        match self {
            Session::Window { child, .. } => matches!(child.try_wait(), Ok(None)),
            Session::Embedded { ended, .. } => !ended.load(Ordering::SeqCst),
        }
    }

    async fn command(&mut self, args: Value) -> Result<()> {
        match self {
            Session::Window { writer, .. } => MpvPlayer::command(writer, args).await,
            Session::Embedded { mpv, .. } => mpv.command(&args),
        }
    }

    /// Quit mpv and release everything.
    async fn close(mut self) {
        let _ = self.command(json!(["quit"])).await;
        match self {
            Session::Window { mut child, endpoint, .. } => {
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                #[cfg(unix)]
                let _ = std::fs::remove_file(&endpoint);
                #[cfg(windows)]
                let _ = endpoint;
            }
            Session::Embedded { mpv, events, .. } => {
                // Renderer first (GL thread), then the event thread, then mpv.
                embed::detach().await;
                let _ = tokio::task::spawn_blocking(move || {
                    if let Some(t) = events {
                        let _ = t.join();
                    }
                    drop(mpv); // mpv_terminate_destroy once the last reference goes
                })
                .await;
            }
        }
    }
}

pub struct MpvPlayer {
    session: Mutex<Option<Session>>,
    events: broadcast::Sender<PlayerEvent>,
    /// Current OSD size in pixels (for overlay layout).
    osd_size: Arc<StdMutex<(f64, f64)>>,
}

const CLICK_MESSAGE: &str = "jellyrust-click";

fn overlay_id(kind: ButtonKind) -> i64 {
    match kind {
        ButtonKind::NextEpisode => 1,
        ButtonKind::SkipIntro => 2,
    }
}

impl MpvPlayer {
    pub fn new() -> Self {
        Self { session: Mutex::new(None), events: broadcast::channel(64).0, osd_size: Arc::new(StdMutex::new((1920.0, 1080.0))) }
    }

    /// Handle one message from mpv (either transport): track the OSD size,
    /// log errors, forward player events.
    fn handle_message(
        v: &Value,
        osd_size: &StdMutex<(f64, f64)>,
        events: &broadcast::Sender<PlayerEvent>,
        last_pos: &mut f64,
    ) {
        if v.get("name").and_then(Value::as_str) == Some("osd-dimensions") {
            if let (Some(w), Some(h)) = (v["data"]["w"].as_f64(), v["data"]["h"].as_f64()) {
                if w > 0.0 && h > 0.0 {
                    *osd_size.lock().expect("osd lock") = (w, h);
                }
            }
            return;
        }
        if v.get("error").is_some_and(|e| e != "success") {
            eprintln!("[mpv] {v}");
        }
        if let Some(ev) = Self::parse_event(v, last_pos) {
            if matches!(ev, PlayerEvent::FileLoaded | PlayerEvent::EndFile { .. }) {
                eprintln!("[mpv] {ev:?}");
                *last_pos = f64::NEG_INFINITY;
            }
            let _ = events.send(ev);
        }
    }

    /// Properties both transports observe (ids are only labels).
    const OBSERVED: [&str; 7] = [
        "time-pos",
        "pause",
        "osd-dimensions",
        "chapter-list",
        "sub-delay",
        "current-tracks/sub/codec",
        "current-tracks/audio/lang",
    ];

    /// Translate one mpv IPC message into a PlayerEvent.
    fn parse_event(v: &Value, last_pos: &mut f64) -> Option<PlayerEvent> {
        match v.get("event")?.as_str()? {
            "file-loaded" => Some(PlayerEvent::FileLoaded),
            "end-file" => Some(PlayerEvent::EndFile {
                reason: v.get("reason").and_then(Value::as_str).unwrap_or("unknown").to_owned(),
            }),
            "property-change" => match v.get("name")?.as_str()? {
                "time-pos" => {
                    let pos = v.get("data")?.as_f64()?;
                    // time-pos fires every frame; forward ~1 s steps and seeks only.
                    ((pos - *last_pos).abs() >= 1.0).then(|| {
                        *last_pos = pos;
                        PlayerEvent::Position(pos)
                    })
                }
                "pause" => Some(PlayerEvent::Paused(v.get("data")?.as_bool()?)),
                "chapter-list" => Some(PlayerEvent::Chapters(
                    v.get("data")?
                        .as_array()?
                        .iter()
                        .filter_map(|c| {
                            Some((c.get("title").and_then(Value::as_str).map(str::to_owned), c.get("time")?.as_f64()?))
                        })
                        .collect(),
                )),
                "sub-delay" => Some(PlayerEvent::SubDelay(v.get("data")?.as_f64()?)),
                "current-tracks/audio/lang" => {
                    Some(PlayerEvent::AudioLang(v.get("data").and_then(Value::as_str).map(str::to_owned)))
                }
                "current-tracks/sub/codec" => {
                    Some(PlayerEvent::SubCodec(v.get("data").and_then(Value::as_str).map(str::to_owned)))
                }
                _ => None,
            },
            "client-message" => {
                let args = v.get("args")?.as_array()?;
                let arg = |i: usize| args.get(i).and_then(Value::as_str);
                if arg(0)? == CLICK_MESSAGE {
                    return Some(PlayerEvent::Click(arg(1)?.parse().ok()?, arg(2)?.parse().ok()?));
                }
                Some(PlayerEvent::Message(arg(0)?.to_owned()))
            }
            _ => None,
        }
    }

    async fn spawn(events: broadcast::Sender<PlayerEvent>, osd_size: Arc<StdMutex<(f64, f64)>>) -> Result<Session> {
        let endpoint = platform::mpv_ipc_endpoint()?;
        #[cfg(unix)]
        let _ = std::fs::remove_file(&endpoint);

        let child = platform::no_console(&mut Command::new(platform::mpv_binary()))
            .args(platform::mpv_extra_args())
            // Stay open between files (autoplay reuses the window);
            // playback.rs closes the player when nothing follows.
            .arg("--idle=yes")
            .arg("--force-window=yes")
            .arg("--keep-open=no")
            .arg(format!("--input-ipc-server={}", endpoint.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| AppError::Player(format!("cannot start mpv ({}): {e}", platform::mpv_binary().display())))?;

        let (reader, mut writer) = Self::connect(&endpoint).await?;
        for (i, name) in Self::OBSERVED.iter().enumerate() {
            Self::command(&mut writer, json!(["observe_property", i + 1, name])).await?;
        }
        tokio::spawn(async move {
            let mut lines = BufReader::new(reader).lines();
            let mut last_pos = f64::NEG_INFINITY;
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                Self::handle_message(&v, &osd_size, &events, &mut last_pos);
            }
            let _ = events.send(PlayerEvent::Exited);
        });
        Ok(Session::Window { child, endpoint, writer })
    }

    /// What the page's player controls show, observed only when embedded
    /// (ids from 101). time-pos, pause, chapters and sub-delay come from OBSERVED.
    /// `video-params/gamma` tells HDR video (pq, hlg) for the HDR badge.
    const UI_OBSERVED: [&str; 8] = [
        "duration",
        "volume",
        "mute",
        "track-list",
        "paused-for-cache",
        "demuxer-cache-time",
        "media-title",
        "video-params/gamma",
    ];

    /// Forward a property change to the page's controls; time-pos at most
    /// 4 times a second (the seek bar interpolates in between).
    fn emit_ui_state(v: &Value, last_emit: &mut std::time::Instant) {
        if v.get("event").and_then(Value::as_str) != Some("property-change") {
            return;
        }
        let Some(name) = v.get("name").and_then(Value::as_str) else { return };
        if !(Self::UI_OBSERVED.contains(&name) || ["time-pos", "pause", "chapter-list", "sub-delay", "fullscreen"].contains(&name)) {
            return;
        }
        if name == "time-pos" {
            if last_emit.elapsed() < Duration::from_millis(250) {
                return;
            }
            *last_emit = std::time::Instant::now();
        }
        embed::emit("player-state", json!({ "name": name, "data": v.get("data").cloned().unwrap_or(Value::Null) }));
    }

    /// libmpv inside the app window, with the app's own controls: same
    /// mpv.conf as the window, but no scripts (uosc) and no OSC.
    async fn spawn_embedded(events: broadcast::Sender<PlayerEvent>, osd_size: Arc<StdMutex<(f64, f64)>>) -> Result<Session> {
        let video = embed::video_options();
        let mpv = tokio::task::spawn_blocking(move || {
            let mut options = vec![
                // libmpv defaults to no config; load ours like mpv does.
                ("config", "yes".to_owned()),
                // The page draws the controls: no uosc.
                ("load-scripts", "no".to_owned()),
                ("input-default-bindings", "yes".to_owned()),
                ("input-vo-keyboard", "no".to_owned()),
                ("terminal", "yes".to_owned()),
                ("msg-level", "all=warn".to_owned()),
            ];
            // The bundled config folder where there's no system one.
            options.extend(platform::libmpv_options());
            // mpv.conf picks a windowed renderer (vo=gpu-next): ours wins.
            let mut forced: Vec<(&str, String)> =
                vec![("idle", "yes".into()), ("keep-open", "no".into()), ("osc", "no".into()), ("osd-bar", "no".into())];
            forced.extend(video);
            fn as_str<'a>(v: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
                v.iter().map(|(k, v)| (*k, v.as_str())).collect()
            }
            Mpv::new(&as_str(&options), &as_str(&forced))
        })
        .await
        .map_err(|e| AppError::Player(e.to_string()))??;
        for (i, name) in Self::OBSERVED.iter().enumerate() {
            mpv.observe(i as u64 + 1, name)?;
        }
        // For `KeepAwake` (with `pause`, observed above).
        mpv.observe(99, "idle-active")?;
        // The f key and the controls' button: drive the app window.
        mpv.observe(100, "fullscreen")?;
        for (i, name) in Self::UI_OBSERVED.iter().enumerate() {
            mpv.observe(i as u64 + 101, name)?;
        }

        let ended = Arc::new(AtomicBool::new(false));
        let thread = {
            let (mpv, ended) = (mpv.clone(), ended.clone());
            std::thread::Builder::new()
                .name("mpv-events".into())
                .spawn(move || {
                    let mut last_pos = f64::NEG_INFINITY;
                    let mut last_emit = std::time::Instant::now();
                    let mut awake = KeepAwake::default();
                    while let Some(v) = mpv.next_event() {
                        awake.update(&v);
                        Self::emit_ui_state(&v, &mut last_emit);
                        if v.get("event").and_then(Value::as_str) == Some("property-change")
                            && v.get("name").and_then(Value::as_str) == Some("video-params/gamma")
                        {
                            embed::video_gamma(v.get("data").and_then(Value::as_str).unwrap_or(""));
                        }
                        if v.get("name").and_then(Value::as_str) == Some("fullscreen") {
                            if let Some(on) = v.get("data").and_then(Value::as_bool) {
                                embed::set_fullscreen(on);
                            }
                            continue;
                        }
                        Self::handle_message(&v, &osd_size, &events, &mut last_pos);
                    }
                    ended.store(true, Ordering::SeqCst);
                    let _ = events.send(PlayerEvent::Exited);
                    // Quit from inside mpv (q, Back): take the video off screen.
                    tauri::async_runtime::spawn(embed::detach());
                })
                .map_err(|e| AppError::Player(e.to_string()))?
        };
        if let Err(e) = embed::attach(mpv.clone()).await {
            let _ = mpv.command(&json!(["quit"]));
            let _ = tokio::task::spawn_blocking(move || {
                let _ = thread.join();
            })
            .await;
            return Err(e);
        }
        Ok(Session::Embedded { mpv, events: Some(thread), ended })
    }

    /// mpv creates the socket shortly after start; retry for up to 5 s.
    #[cfg(unix)]
    async fn connect(endpoint: &PathBuf) -> Result<(tokio::net::unix::OwnedReadHalf, IpcWriter)> {
        for _ in 0..50 {
            if let Ok(s) = tokio::net::UnixStream::connect(endpoint).await {
                return Ok(s.into_split());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(AppError::Player("mpv IPC socket did not appear".into()))
    }

    #[cfg(windows)]
    async fn connect(
        endpoint: &PathBuf,
    ) -> Result<(tokio::io::ReadHalf<tokio::net::windows::named_pipe::NamedPipeClient>, IpcWriter)> {
        use tokio::net::windows::named_pipe::ClientOptions;
        for _ in 0..50 {
            if let Ok(c) = ClientOptions::new().open(endpoint) {
                return Ok(tokio::io::split(c));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(AppError::Player("mpv IPC pipe did not appear".into()))
    }

    async fn command(writer: &mut IpcWriter, args: Value) -> Result<()> {
        let mut line = serde_json::to_vec(&json!({ "command": args }))?;
        line.push(b'\n');
        writer.write_all(&line).await?;
        Ok(())
    }

    /// Send a command to a live session; no-op when mpv isn't running.
    async fn send_if_running(&self, args: Value) -> Result<()> {
        match self.session.lock().await.as_mut() {
            Some(s) => s.command(args).await,
            None => Ok(()),
        }
    }

    /// A command from the controls drawn over embedded video (keys, seek,
    /// property changes). No-op otherwise.
    pub async fn input(&self, args: Value) -> Result<()> {
        match self.session.lock().await.as_mut() {
            Some(s) if s.embedded() => s.command(args).await,
            _ => Ok(()),
        }
    }
}

impl Player for MpvPlayer {
    fn subscribe(&self) -> broadcast::Receiver<PlayerEvent> {
        self.events.subscribe()
    }

    async fn play(&self, req: PlayRequest) -> Result<()> {
        let mut guard = self.session.lock().await;
        // Replace a session that ended (window closed, quit) or is the
        // other kind than this file needs.
        if let Some(mut s) = guard.take() {
            if s.alive() && s.embedded() == req.embedded {
                *guard = Some(s);
            } else {
                s.close().await;
            }
        }
        if guard.is_none() {
            let (events, osd) = (self.events.clone(), self.osd_size.clone());
            *guard = Some(if req.embedded {
                match Self::spawn_embedded(events.clone(), osd.clone()).await {
                    Ok(s) => s,
                    Err(e) => {
                        // No GL, no libmpv...: mpv's own window still works.
                        eprintln!("[embed] {e}; using mpv's window");
                        Self::spawn(events, osd).await?
                    }
                }
            } else {
                Self::spawn(events, osd).await?
            });
        }
        let s = guard.as_mut().expect("session just set");
        s.command(json!(["set_property", "http-header-fields", req.http_headers])).await?;
        s.command(json!(["set_property", "force-media-title", req.title])).await?;
        let start = req.start_seconds.filter(|s| *s > 0.0).map(|s| format!("{s:.3}")).unwrap_or("none".into());
        s.command(json!(["set_property", "start", start])).await?;
        // Options applied to the next loadfile.
        s.command(json!(["set_property", "sub-files", req.sub_files])).await?;
        s.command(json!(["set_property", "aid", req.audio.mpv_value()])).await?;
        s.command(json!(["set_property", "sid", req.subtitle.mpv_value()])).await?;
        for (name, value) in req.options {
            s.command(json!(["set_property", name, value])).await?;
        }
        s.command(json!(["loadfile", req.url, "replace"])).await?;
        Ok(())
    }

    async fn show_message(&self, text: &str, ms: u32) -> Result<()> {
        self.send_if_running(json!(["show-text", text, ms])).await
    }

    async fn show_button(&self, kind: ButtonKind, fill: Option<f64>) -> Result<()> {
        // Embedded: the page draws it (Enter/Escape stay bound in mpv, so
        // the page's button just presses Enter).
        if self.session.lock().await.as_ref().is_some_and(Session::embedded) {
            let kind = match kind {
                ButtonKind::NextEpisode => "next",
                ButtonKind::SkipIntro => "skip",
            };
            embed::emit("player-button", json!({ "kind": kind, "fill": fill }));
            return Ok(());
        }
        let id = overlay_id(kind);
        let cmd = match fill {
            Some(f) => {
                let (w, h) = *self.osd_size.lock().expect("osd lock");
                json!({ "name": "osd-overlay", "id": id, "format": "ass-events",
                        "data": button_ass(w, h, kind, f), "res_x": w as i64, "res_y": h as i64, "z": 10 })
            }
            None => json!({ "name": "osd-overlay", "id": id, "format": "none", "data": "" }),
        };
        self.send_if_running(cmd).await
    }

    async fn set_property(&self, name: &str, value: Value) -> Result<()> {
        self.send_if_running(json!(["set_property", name, value])).await
    }

    async fn seek(&self, seconds: f64) -> Result<()> {
        self.send_if_running(json!(["seek", seconds, "absolute"])).await
    }

    async fn bind_key(&self, key: &str, message: &str) -> Result<()> {
        self.send_if_running(json!(["keybind", key, format!("script-message {message}")])).await
    }

    async fn bind_click(&self, on: bool) -> Result<()> {
        // uosc only grabs the mouse over its own controls, which the button
        // sits above. Positions are expanded by mpv when the click happens.
        let cmd = if on { format!("script-message {CLICK_MESSAGE} ${{mouse-pos/x}} ${{mouse-pos/y}}") } else { "ignore".into() };
        self.send_if_running(json!(["keybind", "MBTN_LEFT", cmd])).await
    }

    fn hits_button(&self, x: f64, y: f64) -> bool {
        let (w, h) = *self.osd_size.lock().expect("osd lock");
        let (bx, by, bw, bh) = button_rect(w, h);
        (bx..=bx + bw).contains(&x) && (by..=by + bh).contains(&y)
    }

    async fn rebind_key(&self, key: &str, command: &str) -> Result<()> {
        self.send_if_running(json!(["keybind", key, command])).await
    }

    async fn stop(&self) -> Result<()> {
        if let Some(s) = self.session.lock().await.take() {
            s.close().await;
        }
        Ok(())
    }

    async fn info(&self) -> PlayerInfo {
        let binary = platform::mpv_binary();
        let out = platform::no_console(&mut Command::new(platform::mpv_console_binary()))
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .await;
        let (version, error) = match out {
            Ok(o) if o.status.success() => {
                (String::from_utf8_lossy(&o.stdout).lines().next().map(str::to_owned), None)
            }
            Ok(o) => (None, Some(format!("mpv exited with {}", o.status))),
            Err(e) => (None, Some(e.to_string())),
        };
        PlayerInfo { binary: binary.display().to_string(), version, error }
    }
}

/// Rounded rectangle as an ASS vector drawing (circular corners via the
/// usual 0.5523 Bézier approximation).
fn rounded_rect(w: f64, h: f64, r: f64) -> String {
    let r = r.min(w / 2.0).min(h / 2.0);
    let k = r * (1.0 - 0.5523);
    let (a, b) = (w - r, h - r);
    format!(
        "m {r:.1} 0 l {a:.1} 0 b {:.1} 0 {w:.1} {k:.1} {w:.1} {r:.1} l {w:.1} {b:.1} b {w:.1} {:.1} {:.1} {h:.1} {a:.1} {h:.1} \
         l {r:.1} {h:.1} b {k:.1} {h:.1} 0 {:.1} 0 {b:.1} l 0 {r:.1} b 0 {k:.1} {k:.1} 0 {r:.1} 0",
        w - k,
        h - k,
        w - k,
        h - k
    )
}

const BUTTON_BG: &str = "EFEFEF"; // #efefef (ASS colours are BGR)
const BUTTON_FILL: &str = "FFFFFF"; // #fff
const BUTTON_TEXT: &str = "141414";

/// Bottom-right Netflix-style button, laid out in OSD pixels (scaled from
/// 1080p). `fill` (0..=1) sweeps a white fill left to right.
/// Button position and size (x, y, w, h) in OSD pixels: bottom right,
/// above uosc's timeline/controls.
fn button_rect(osd_w: f64, osd_h: f64) -> (f64, f64, f64, f64) {
    let s = (osd_h / 1080.0).max(0.5);
    let (w, h, margin) = (300.0 * s, 64.0 * s, 48.0 * s);
    (osd_w - margin - w, osd_h - 150.0 * s - h, w, h)
}

fn button_ass(osd_w: f64, osd_h: f64, kind: ButtonKind, fill: f64) -> String {
    let s = (osd_h / 1080.0).max(0.5);
    let (x, y, w, h) = button_rect(osd_w, osd_h);
    let r = 20.0 * s;
    let fill_w = w * fill.clamp(0.0, 1.0);
    let shape = |color: &str, extra: &str, path: String| {
        format!("{{\\an7\\pos({x:.0},{y:.0})\\bord0\\shad0\\1c&H{color}&{extra}\\p1}}{path}{{\\p0}}")
    };
    // Soft drop shadow: blurred translucent copy, nudged down.
    let shadow = format!(
        "{{\\an7\\pos({x:.0},{:.0})\\bord0\\shad0\\blur{:.0}\\1c&H000000&\\1a&H50&\\p1}}{}{{\\p0}}",
        y + 8.0 * s,
        18.0 * s,
        rounded_rect(w, h, r)
    );
    let mut events = vec![shadow, shape(BUTTON_BG, "", rounded_rect(w, h, r))];
    if fill_w >= 1.0 {
        // Same rounded shape, clipped to the elapsed width.
        let clip = format!("\\clip({x:.0},{y:.0},{:.0},{:.0})", x + fill_w, y + h);
        events.push(shape(BUTTON_FILL, &clip, rounded_rect(w, h, r)));
    }
    // Icon (▶ or ▶▶) + label, vertically centred.
    let (tri_w, tri_h) = (20.0 * s, 24.0 * s);
    let (triangles, label) = match kind {
        ButtonKind::NextEpisode => (1, "Next episode"),
        ButtonKind::SkipIntro => (2, "Skip intro"),
    };
    let icon_x = x + 30.0 * s;
    for i in 0..triangles {
        events.push(format!(
            "{{\\an7\\pos({:.0},{:.0})\\bord0\\shad0\\1c&H{BUTTON_TEXT}&\\p1}}m 0 0 l {tri_w:.0} {:.0} l 0 {tri_h:.0}{{\\p0}}",
            icon_x + f64::from(i) * tri_w * 0.85,
            y + (h - tri_h) / 2.0,
            tri_h / 2.0
        ));
    }
    let label_x = icon_x + tri_w * (0.85 * f64::from(triangles - 1) + 1.0) + 16.0 * s;
    events.push(format!(
        "{{\\an4\\pos({:.0},{:.0})\\fs{:.0}\\b1\\bord0\\shad0\\1c&H{BUTTON_TEXT}&}}{label}",
        label_x,
        y + h / 2.0,
        30.0 * s
    ));
    events.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_throttles_mpv_events() {
        let mut last = f64::NEG_INFINITY;
        let ev = |s: &str, last: &mut f64| MpvPlayer::parse_event(&serde_json::from_str(s).unwrap(), last);
        assert_eq!(ev(r#"{"event":"file-loaded"}"#, &mut last), Some(PlayerEvent::FileLoaded));
        let pos = r#"{"event":"property-change","id":1,"name":"time-pos","data":10.0}"#;
        assert_eq!(ev(pos, &mut last), Some(PlayerEvent::Position(10.0)));
        let small = r#"{"event":"property-change","id":1,"name":"time-pos","data":10.4}"#;
        assert_eq!(ev(small, &mut last), None);
        let pause = r#"{"event":"property-change","id":2,"name":"pause","data":true}"#;
        assert_eq!(ev(pause, &mut last), Some(PlayerEvent::Paused(true)));
        let end = r#"{"event":"end-file","reason":"eof","playlist_entry_id":1}"#;
        assert_eq!(ev(end, &mut last), Some(PlayerEvent::EndFile { reason: "eof".into() }));
        let msg = r#"{"event":"client-message","args":["jellyrust-next-now"]}"#;
        assert_eq!(ev(msg, &mut last), Some(PlayerEvent::Message("jellyrust-next-now".into())));
        let ch = r#"{"event":"property-change","id":4,"name":"chapter-list","data":[{"title":"Chapter 01","time":0.0},{"time":34.5}]}"#;
        assert_eq!(
            ev(ch, &mut last),
            Some(PlayerEvent::Chapters(vec![(Some("Chapter 01".into()), 0.0), (None, 34.5)]))
        );
        let delay = r#"{"event":"property-change","id":5,"name":"sub-delay","data":-0.5}"#;
        assert_eq!(ev(delay, &mut last), Some(PlayerEvent::SubDelay(-0.5)));
        let codec = r#"{"event":"property-change","id":6,"name":"current-tracks/sub/codec","data":"hdmv_pgs_subtitle"}"#;
        assert_eq!(ev(codec, &mut last), Some(PlayerEvent::SubCodec(Some("hdmv_pgs_subtitle".into()))));
        let off = r#"{"event":"property-change","id":6,"name":"current-tracks/sub/codec"}"#;
        assert_eq!(ev(off, &mut last), Some(PlayerEvent::SubCodec(None)));
        let lang = r#"{"event":"property-change","id":7,"name":"current-tracks/audio/lang","data":"jpn"}"#;
        assert_eq!(ev(lang, &mut last), Some(PlayerEvent::AudioLang(Some("jpn".into()))));
        let no_lang = r#"{"event":"property-change","id":7,"name":"current-tracks/audio/lang"}"#;
        assert_eq!(ev(no_lang, &mut last), Some(PlayerEvent::AudioLang(None)));
        let click = r#"{"event":"client-message","args":["jellyrust-click","1700","850"]}"#;
        assert_eq!(ev(click, &mut last), Some(PlayerEvent::Click(1700.0, 850.0)));
        let (bx, by, bw, bh) = button_rect(1920.0, 1080.0);
        assert!(bx + bw < 1920.0 && by + bh < 1080.0 - 100.0);
        let none = r#"{"event":"property-change","id":1,"name":"time-pos"}"#;
        let ass = button_ass(1920.0, 1080.0, ButtonKind::NextEpisode, 0.5);
        // shadow, background, fill, icon, label
        assert_eq!(ass.lines().count(), 5);
        assert!(ass.contains("Next episode") && ass.contains("\\clip(") && ass.contains("&HEFEFEF&"));
        assert!(!ass.contains("\\\\"), "no doubled backslashes");
        // No fill; two triangles for skip.
        let skip = button_ass(1920.0, 1080.0, ButtonKind::SkipIntro, 0.0);
        assert_eq!(skip.lines().count(), 5);
        assert!(skip.contains("Skip intro") && !skip.contains("\\clip("));
        assert_eq!(ev(none, &mut last), None);
    }

    /// Spawn the real mpv (`JELLYRUST_MPV` or PATH), play a file and stop.
    /// Opens a window, so only run on demand (macOS CI does).
    #[tokio::test]
    #[ignore]
    async fn drives_real_mpv() {
        let media = std::env::temp_dir().join(format!("jr-silence-{}.wav", std::process::id()));
        // 2 s of 8 kHz mono 8-bit silence.
        let mut wav = b"RIFF\xa4\x3e\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x80\x3e\0\0".to_vec();
        wav.resize(wav.len() + 16_000, 128);
        std::fs::write(&media, wav).unwrap();

        let player = MpvPlayer::new();
        let mut events = player.subscribe();
        player
            .play(PlayRequest {
                url: media.display().to_string(),
                http_headers: Vec::new(),
                title: "test".into(),
                start_seconds: None,
                audio: crate::player::Track::Auto,
                subtitle: crate::player::Track::Off,
                sub_files: Vec::new(),
                // CI machines may have no sound device (Windows runners):
                // a sound-only file would end in an error there.
                options: vec![("ao", json!("null"))],
                embedded: false,
            })
            .await
            .unwrap();
        let mut loaded = false;
        let end = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                match events.recv().await.unwrap() {
                    PlayerEvent::FileLoaded => loaded = true,
                    PlayerEvent::EndFile { reason } => break reason,
                    PlayerEvent::Exited => break "mpv exited".into(),
                    _ => {}
                }
            }
        })
        .await
        .expect("playback did not finish");
        player.stop().await.unwrap();
        std::fs::remove_file(media).unwrap();
        assert!(loaded);
        assert_eq!(end, "eof");
    }

    /// `JELLYRUST_DUMP_ASS=/path cargo test dump_up_next_card -- --ignored`
    /// writes the card's ASS events to inspect/render them.
    #[test]
    #[ignore]
    fn dump_up_next_card() {
        let kind = if std::env::var("JELLYRUST_DUMP_SKIP").is_ok() { ButtonKind::SkipIntro } else { ButtonKind::NextEpisode };
        std::fs::write(std::env::var("JELLYRUST_DUMP_ASS").unwrap(), button_ass(1920.0, 1080.0, kind, if kind == ButtonKind::NextEpisode { 0.45 } else { 0.0 })).unwrap();
    }
}
