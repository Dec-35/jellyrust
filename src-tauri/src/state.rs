use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde::Serialize;
use tokio::sync::{Mutex, RwLock};

use crate::config::Config;
use crate::error::{AppError, Result};
use crate::jellyfin::JellyfinClient;
use crate::player::mpv::MpvPlayer;
use crate::trailers::Trailers;

pub struct AppState {
    pub http: reqwest::Client,
    pub config_dir: PathBuf,
    pub config: Mutex<Config>,
    pub client: RwLock<Option<JellyfinClient>>,
    /// The signed-in user is a Jellyfin administrator.
    pub admin: AtomicBool,
    pub seerr: Mutex<crate::seerr::Slot>,
    /// Title, poster and year by "movie:id"/"tv:id", for the request list.
    pub titles: Mutex<std::collections::HashMap<String, (String, Option<String>, Option<i32>)>>,
    pub player: MpvPlayer,
    pub image_cache: PathBuf,
    /// Playbacks currently loaded in the player (reported to Jellyfin).
    pub playing: AtomicUsize,
    /// Window was closed during playback: exit once playback ends.
    pub quit_when_idle: AtomicBool,
    /// What the player shows right now (for the subtitle panel).
    pub now_playing: Mutex<Option<NowPlaying>>,
    pub trailers: Trailers,
    /// Service API keys read from the keyring (by account), cached.
    pub api_keys: Mutex<std::collections::HashMap<String, Option<String>>>,
    /// Library TMDB ids (user id, fetched at, ids), refreshed every few minutes.
    pub owned_tmdb: Mutex<Option<(String, std::time::Instant, std::collections::HashMap<String, String>)>>,
    /// Home recommendations (user id, computed at, rows).
    /// TMDB trending lists by window ("day"/"week").
    pub trending: Mutex<std::collections::HashMap<String, (std::time::Instant, Vec<crate::tmdb::TmdbItem>)>>,
    /// Serialises watch-history file updates.
    pub history_lock: Mutex<()>,
    /// Serialises request-file updates.
    pub requests_lock: Mutex<()>,
    /// Download speeds, measured across reads of the queue.
    pub speeds: Mutex<crate::speed::SpeedMeter>,
    /// TMDB poster files by "movie:id"/"tv:id" (queue items Radarr/Sonarr
    /// don't give one for).
    pub posters: Mutex<std::collections::HashMap<String, Option<String>>>,
    /// Last-known home data per user, for an instant start.
    pub snapshots: crate::snapshots::Snapshots,
    pub recommendations: Mutex<Option<(String, std::time::Instant, Vec<crate::discover::RecRow>)>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NowPlaying {
    /// Identifies the playback that owns this entry.
    #[serde(skip)]
    pub session: String,
    pub title: String,
    /// What the delay is saved for (series or movie name).
    pub delay_title: String,
    #[serde(skip)]
    pub delay_key: String,
    /// Subtitle delay in seconds.
    pub delay: f64,
    /// A subtitle track is shown.
    pub subtitles_on: bool,
    /// It's an image (PGS/VobSub) track: only size and position apply.
    pub image_subtitles: bool,
    /// For the player's episodes menu and Next button.
    pub item_id: String,
    pub series_id: Option<String>,
    pub season_id: Option<String>,
    /// Episode after this one, once known.
    pub next_id: Option<String>,
    /// What Jellyfin knows about the subtitle files handed to mpv by URL
    /// (mpv only sees "stream.srt").
    pub external_subs: Vec<ExternalSubtitle>,
    /// Streaming quality of this playback, and the presets to switch to.
    pub quality: crate::quality::Quality,
    pub qualities: Vec<crate::quality::Preset>,
    /// Tracks it started with, in Jellyfin's indexes (subtitle -1 = off):
    /// a transcode only carries the audio picked here.
    pub audio_index: Option<i32>,
    pub subtitle_index: Option<i32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSubtitle {
    /// Jellyfin's stream index.
    pub index: i32,
    /// As mpv reports it (`external-filename`).
    pub url: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub forced: bool,
}

impl AppState {
    pub async fn client(&self) -> Result<JellyfinClient> {
        self.client.read().await.clone().ok_or(AppError::NotLoggedIn)
    }

    pub fn is_admin(&self) -> bool {
        self.admin.load(Ordering::SeqCst)
    }

    /// Radarr, Sonarr and Bazarr are for administrators.
    pub fn require_admin(&self) -> Result<()> {
        self.is_admin().then_some(()).ok_or_else(|| AppError::Other("Only an administrator can do that".into()))
    }
}
