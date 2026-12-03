use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize};

use tokio::sync::{Mutex, RwLock};

use crate::config::Config;
use crate::error::{AppError, Result};
use crate::jellyfin::JellyfinClient;
use crate::player::mpv::MpvPlayer;

pub struct AppState {
    pub http: reqwest::Client,
    pub config_dir: PathBuf,
    pub config: Mutex<Config>,
    pub client: RwLock<Option<JellyfinClient>>,
    pub player: MpvPlayer,
    pub image_cache: PathBuf,
    /// Playbacks currently loaded in the player (reported to Jellyfin).
    pub playing: AtomicUsize,
    /// Window was closed during playback: exit once playback ends.
    pub quit_when_idle: AtomicBool,
}

impl AppState {
    pub async fn client(&self) -> Result<JellyfinClient> {
        self.client.read().await.clone().ok_or(AppError::NotLoggedIn)
    }
}
