//! Playback behind a trait. mpv runs either in its own window (IPC) or
//! inside the app window (libmpv render API, `embed`).

pub mod embed;
mod keep_awake;
pub mod libmpv;
pub mod mpv;

use serde::Serialize;
use serde_json::Value;
use tokio::sync::broadcast;

use crate::error::Result;

/// mpv track selection (`aid` / `sid`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Track {
    Auto,
    Off,
    /// 1-based mpv track id within its type.
    Id(i64),
}

impl Track {
    pub fn mpv_value(self) -> String {
        match self {
            Track::Auto => "auto".into(),
            Track::Off => "no".into(),
            Track::Id(n) => n.to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlayRequest {
    pub url: String,
    /// Extra HTTP headers (e.g. Jellyfin auth). Sent over IPC, never on the command line.
    pub http_headers: Vec<String>,
    pub title: String,
    pub start_seconds: Option<f64>,
    pub audio: Track,
    pub subtitle: Track,
    /// External subtitle URLs, loaded after the embedded tracks.
    pub sub_files: Vec<String>,
    /// Other player options set before loading (e.g. subtitle style).
    pub options: Vec<(&'static str, Value)>,
    /// Draw inside the app window (libmpv) instead of mpv's own window.
    pub embedded: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerInfo {
    pub binary: String,
    pub version: Option<String>,
    pub error: Option<String>,
}

/// Playback events, used to report progress back to Jellyfin.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    FileLoaded,
    /// Playback position in seconds (throttled to ~1 s steps, plus seeks).
    Position(f64),
    Paused(bool),
    /// Current file ended: "eof", "stop" (replaced), "quit", "error"...
    EndFile { reason: String },
    /// Player process/window went away.
    Exited,
    /// `script-message` from a key bound with `Player::bind_key`.
    Message(String),
    /// Left click in the player window while a button is shown (OSD pixels).
    Click(f64, f64),
    /// Chapters of the loaded file as (title, start seconds).
    Chapters(Vec<(Option<String>, f64)>),
    /// Subtitle delay in seconds (changed by us or by keys in the player).
    SubDelay(f64),
    /// Codec of the subtitle track being shown (`None` = subtitles off).
    SubCodec(Option<String>),
    /// Language tag of the audio track playing (`None` = unknown or none).
    AudioLang(Option<String>),
}

/// Netflix-style buttons drawn in the player window (bottom right).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// Fills left to right during the autoplay countdown.
    NextEpisode,
    SkipIntro,
}

#[allow(async_fn_in_trait)]
pub trait Player {
    /// Subscribe before calling `play` so `FileLoaded` isn't missed.
    fn subscribe(&self) -> broadcast::Receiver<PlayerEvent>;
    async fn play(&self, req: PlayRequest) -> Result<()>;
    async fn stop(&self) -> Result<()>;
    /// Plain on-screen message for `ms` milliseconds.
    async fn show_message(&self, text: &str, ms: u32) -> Result<()>;
    /// Show/update a button (`Some(fill 0..=1)`) or remove it (`None`).
    async fn show_button(&self, kind: ButtonKind, fill: Option<f64>) -> Result<()>;
    /// Set a player property on the running player (no-op when idle).
    async fn set_property(&self, name: &str, value: Value) -> Result<()>;
    /// Seek to an absolute position in seconds.
    async fn seek(&self, seconds: f64) -> Result<()>;
    /// Make a click on the button emit `PlayerEvent::Click` (`false` restores the default).
    async fn bind_click(&self, on: bool) -> Result<()>;
    /// Whether an OSD point is on the bottom-right button.
    fn hits_button(&self, x: f64, y: f64) -> bool;
    /// Bind `key` in the player window to emit `PlayerEvent::Message(message)`.
    async fn bind_key(&self, key: &str, message: &str) -> Result<()>;
    /// Restore a key's default command.
    async fn rebind_key(&self, key: &str, command: &str) -> Result<()>;
    async fn info(&self) -> PlayerInfo;
}
