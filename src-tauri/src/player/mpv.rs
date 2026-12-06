//! External mpv window controlled over JSON IPC.

use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, broadcast};

use super::{ButtonKind, PlayRequest, Player, PlayerEvent, PlayerInfo};
use crate::error::{AppError, Result};
use crate::platform;

#[cfg(unix)]
type IpcWriter = tokio::net::unix::OwnedWriteHalf;
#[cfg(windows)]
type IpcWriter = tokio::io::WriteHalf<tokio::net::windows::named_pipe::NamedPipeClient>;

struct Session {
    child: Child,
    endpoint: PathBuf,
    writer: IpcWriter,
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

        let child = Command::new(platform::mpv_binary())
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
        Self::command(&mut writer, json!(["observe_property", 1, "time-pos"])).await?;
        Self::command(&mut writer, json!(["observe_property", 2, "pause"])).await?;
        Self::command(&mut writer, json!(["observe_property", 3, "osd-dimensions"])).await?;
        Self::command(&mut writer, json!(["observe_property", 4, "chapter-list"])).await?;
        Self::command(&mut writer, json!(["observe_property", 5, "sub-delay"])).await?;
        Self::command(&mut writer, json!(["observe_property", 6, "current-tracks/sub/codec"])).await?;
        Self::command(&mut writer, json!(["observe_property", 7, "current-tracks/audio/lang"])).await?;
        tokio::spawn(async move {
            let mut lines = BufReader::new(reader).lines();
            let mut last_pos = f64::NEG_INFINITY;
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                if v.get("name").and_then(Value::as_str) == Some("osd-dimensions") {
                    if let (Some(w), Some(h)) = (v["data"]["w"].as_f64(), v["data"]["h"].as_f64()) {
                        if w > 0.0 && h > 0.0 {
                            *osd_size.lock().expect("osd lock") = (w, h);
                        }
                    }
                    continue;
                }
                if v.get("error").is_some_and(|e| e != "success") {
                    eprintln!("[mpv] {line}");
                }
                if let Some(ev) = Self::parse_event(&v, &mut last_pos) {
                    if matches!(ev, PlayerEvent::FileLoaded | PlayerEvent::EndFile { .. }) {
                        eprintln!("[mpv] {ev:?}");
                        last_pos = f64::NEG_INFINITY;
                    }
                    let _ = events.send(ev);
                }
            }
            let _ = events.send(PlayerEvent::Exited);
        });
        Ok(Session { child, endpoint, writer })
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
            Some(s) => Self::command(&mut s.writer, args).await,
            None => Ok(()),
        }
    }

    fn cleanup(s: &Session) {
        #[cfg(unix)]
        let _ = std::fs::remove_file(&s.endpoint);
        #[cfg(windows)]
        let _ = &s.endpoint;
    }
}

impl Player for MpvPlayer {
    fn subscribe(&self) -> broadcast::Receiver<PlayerEvent> {
        self.events.subscribe()
    }

    async fn play(&self, req: PlayRequest) -> Result<()> {
        let mut guard = self.session.lock().await;
        // Drop a session whose mpv window was closed by the user.
        if let Some(s) = guard.as_mut() {
            if !matches!(s.child.try_wait(), Ok(None)) {
                Self::cleanup(s);
                *guard = None;
            }
        }
        if guard.is_none() {
            *guard = Some(Self::spawn(self.events.clone(), self.osd_size.clone()).await?);
        }
        let s = guard.as_mut().expect("session just set");
        let w = &mut s.writer;
        Self::command(w, json!(["set_property", "http-header-fields", req.http_headers])).await?;
        Self::command(w, json!(["set_property", "force-media-title", req.title])).await?;
        let start = req.start_seconds.filter(|s| *s > 0.0).map(|s| format!("{s:.3}")).unwrap_or("none".into());
        Self::command(w, json!(["set_property", "start", start])).await?;
        // Options applied to the next loadfile.
        Self::command(w, json!(["set_property", "sub-files", req.sub_files])).await?;
        Self::command(w, json!(["set_property", "aid", req.audio.mpv_value()])).await?;
        Self::command(w, json!(["set_property", "sid", req.subtitle.mpv_value()])).await?;
        for (name, value) in req.options {
            Self::command(w, json!(["set_property", name, value])).await?;
        }
        Self::command(w, json!(["loadfile", req.url, "replace"])).await?;
        Ok(())
    }

    async fn show_message(&self, text: &str, ms: u32) -> Result<()> {
        self.send_if_running(json!(["show-text", text, ms])).await
    }

    async fn show_button(&self, kind: ButtonKind, fill: Option<f64>) -> Result<()> {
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
        if let Some(mut s) = self.session.lock().await.take() {
            let _ = Self::command(&mut s.writer, json!(["quit"])).await;
            let _ = tokio::time::timeout(Duration::from_secs(2), s.child.wait()).await;
            Self::cleanup(&s);
        }
        Ok(())
    }

    async fn info(&self) -> PlayerInfo {
        let binary = platform::mpv_binary();
        let out = Command::new(&binary).arg("--version").stdin(Stdio::null()).output().await;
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
                options: Vec::new(),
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
