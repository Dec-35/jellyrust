//! Non-secret settings persisted as JSON in the app config dir
//! (`~/.var/app/fr.akelio.JellyRust/config/...` under Flatpak).

use std::path::{Path, PathBuf};

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::subtitles::SubtitleStyle;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub server_url: String,
    pub server_name: String,
    pub user_id: String,
    pub user_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Stable per-install id Jellyfin uses to track this device's sessions.
    pub device_id: String,
    pub session: Option<SessionInfo>,
    /// Last server URL typed on the login screen.
    pub last_server_url: Option<String>,
    /// Next Up episodes the user dismissed. Keyed by episode, so the series
    /// returns once its next-up episode changes (Jellyfin has no server-side hide).
    pub hidden_next_up: Vec<String>,
    /// Play the next episode when one finishes (default on).
    pub autoplay_next: Option<bool>,
    /// Play trailers in the background of detail pages (default on).
    pub trailers: Option<bool>,
    pub radarr: crate::arr::ArrConfig,
    pub sonarr: crate::arr::ArrConfig,
    pub bazarr_url: Option<String>,
    /// Subtitle appearance per Jellyfin user id.
    pub subtitle_styles: HashMap<String, SubtitleStyle>,
    /// Subtitle delay in seconds per title (see `subtitles::delay_key`).
    pub subtitle_delays: HashMap<String, f64>,
}

impl Config {
    pub fn autoplay_next(&self) -> bool {
        self.autoplay_next.unwrap_or(true)
    }

    /// Style for the signed-in user (defaults when unset).
    pub fn subtitle_style(&self) -> SubtitleStyle {
        self.session
            .as_ref()
            .and_then(|s| self.subtitle_styles.get(&s.user_id))
            .cloned()
            .unwrap_or_default()
    }

    pub fn subtitle_delay(&self, key: &str) -> f64 {
        self.subtitle_delays.get(key).copied().unwrap_or(0.0)
    }

    pub fn trailers(&self) -> bool {
        self.trailers.unwrap_or(true)
    }

    pub fn path(dir: &Path) -> PathBuf {
        dir.join("config.json")
    }

    pub fn load(dir: &Path) -> Self {
        let mut cfg: Config = std::fs::read(Self::path(dir))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if cfg.device_id.is_empty() {
            cfg.device_id = uuid::Uuid::new_v4().simple().to_string();
            let _ = cfg.save(dir);
        }
        cfg
    }

    /// Atomic write: temp file + rename.
    pub fn save(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join("config.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, Self::path(dir))?;
        Ok(())
    }
}
