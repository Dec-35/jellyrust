//! External mpv window controlled over JSON IPC.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, broadcast};

use super::{PlayRequest, Player, PlayerEvent, PlayerInfo};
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
}

impl MpvPlayer {
    pub fn new() -> Self {
        Self { session: Mutex::new(None), events: broadcast::channel(64).0 }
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
                _ => None,
            },
            _ => None,
        }
    }

    async fn spawn(events: broadcast::Sender<PlayerEvent>) -> Result<Session> {
        let endpoint = platform::mpv_ipc_endpoint()?;
        #[cfg(unix)]
        let _ = std::fs::remove_file(&endpoint);

        let child = Command::new(platform::mpv_binary())
            // Quit when playback ends instead of leaving an empty window.
            .arg("--idle=once")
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
        tokio::spawn(async move {
            let mut lines = BufReader::new(reader).lines();
            let mut last_pos = f64::NEG_INFINITY;
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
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
            *guard = Some(Self::spawn(self.events.clone()).await?);
        }
        let s = guard.as_mut().expect("session just set");
        let w = &mut s.writer;
        Self::command(w, json!(["set_property", "http-header-fields", req.http_headers])).await?;
        Self::command(w, json!(["set_property", "force-media-title", req.title])).await?;
        let start = req.start_seconds.filter(|s| *s > 0.0).map(|s| format!("{s:.3}")).unwrap_or("none".into());
        Self::command(w, json!(["set_property", "start", start])).await?;
        Self::command(w, json!(["loadfile", req.url, "replace"])).await?;
        Ok(())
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
        let none = r#"{"event":"property-change","id":1,"name":"time-pos"}"#;
        assert_eq!(ev(none, &mut last), None);
    }
}
