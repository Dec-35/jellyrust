//! Playback behind a trait so the external-mpv implementation (v1) can be
//! swapped for an embedded render-API player (v2).

pub mod mpv;

use serde::Serialize;
use tokio::sync::broadcast;

use crate::error::Result;

#[derive(Debug, Clone)]
pub struct PlayRequest {
    pub url: String,
    /// Extra HTTP headers (e.g. Jellyfin auth). Sent over IPC, never on the command line.
    pub http_headers: Vec<String>,
    pub title: String,
    pub start_seconds: Option<f64>,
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
}

#[allow(async_fn_in_trait)]
pub trait Player {
    /// Subscribe before calling `play` so `FileLoaded` isn't missed.
    fn subscribe(&self) -> broadcast::Receiver<PlayerEvent>;
    async fn play(&self, req: PlayRequest) -> Result<()>;
    async fn stop(&self) -> Result<()>;
    async fn info(&self) -> PlayerInfo;
}
