//! Non-secret settings persisted as JSON in the user's config directory,
//! outside the app's own folders (see `platform::settings_dir`).

use std::io::Write;
use std::path::{Path, PathBuf};

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::subtitles::SubtitleStyle;

const FILE: &str = "config.json";
/// Copy of the last good save, used if the main file is lost or unreadable.
const BACKUP: &str = "config.json.bak";

/// The folder to use: `shared`, first filled from `legacy` (where earlier
/// versions kept settings) if it has none yet. The old files are left alone.
/// Falls back to `legacy` if they can't be copied, so nobody is signed out.
pub fn shared_dir(shared: PathBuf, legacy: PathBuf) -> PathBuf {
    let has_config = |d: &Path| d.join(FILE).exists() || d.join(BACKUP).exists();
    if has_config(&shared) || !has_config(&legacy) {
        return shared;
    }
    match migrate(&legacy, &shared) {
        Ok(()) => shared,
        Err(e) => {
            log::warn!("couldn't move settings to {}: {e}", shared.display());
            legacy
        }
    }
}

/// Copy a settings folder. `config.json` goes last: its presence marks the
/// copy as complete, so an interrupted one is redone.
fn migrate(from: &Path, to: &Path) -> std::io::Result<()> {
    copy_dir(from, to, Some(FILE))?;
    if from.join(FILE).exists() {
        std::fs::copy(from.join(FILE), to.join(FILE))?;
    }
    Ok(())
}

fn copy_dir(from: &Path, to: &Path, skip: Option<&str>) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        if skip.is_some_and(|s| entry.file_name() == s) {
            continue;
        }
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target, None)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub server_url: String,
    pub server_name: String,
    pub user_id: String,
    pub user_name: String,
    /// Jellyfin administrator, as of the last sign-in or start.
    #[serde(default)]
    pub is_admin: bool,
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
    /// Play inside the app window instead of mpv's own (default on).
    pub embedded_player: Option<bool>,
    /// Send error reports to the developer (default on).
    pub error_reports: Option<bool>,
    /// Streaming quality, kept from the player's settings menu.
    pub quality: Option<crate::quality::Quality>,
    pub radarr: crate::arr::ArrConfig,
    pub sonarr: crate::arr::ArrConfig,
    pub bazarr_url: Option<String>,
    /// Seerr's address: unset = derived from the Jellyfin URL, empty = off.
    pub requests_url: Option<String>,
    /// Subtitle appearance per Jellyfin user id.
    pub subtitle_styles: HashMap<String, SubtitleStyle>,
    /// Subtitle delay in seconds per title (see `subtitles::delay_key`).
    pub subtitle_delays: HashMap<String, f64>,
    /// Audio language the user last chose, per series / movie (same key as
    /// the delay): episodes of a show start in it, whatever the server's
    /// default is.
    pub audio_languages: HashMap<String, String>,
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

    pub fn embedded_player(&self) -> bool {
        self.embedded_player.unwrap_or(true)
    }

    pub fn error_reports(&self) -> bool {
        self.error_reports.unwrap_or(true)
    }

    pub fn trailers(&self) -> bool {
        self.trailers.unwrap_or(true)
    }

    pub fn path(dir: &Path) -> PathBuf {
        dir.join(FILE)
    }

    pub fn load(dir: &Path) -> Self {
        let read = |path: PathBuf| -> Option<Config> { serde_json::from_slice(&std::fs::read(path).ok()?).ok() };
        let main = read(Self::path(dir));
        if main.is_none() && Self::path(dir).exists() {
            // Keep the damaged file for inspection instead of overwriting it.
            log::warn!("{} is unreadable, trying the backup", Self::path(dir).display());
            let _ = std::fs::rename(Self::path(dir), dir.join("config.json.broken"));
        }
        let restored = main.is_none();
        let mut cfg = main.or_else(|| read(dir.join(BACKUP))).unwrap_or_default();
        if cfg.device_id.is_empty() || restored {
            if cfg.device_id.is_empty() {
                cfg.device_id = uuid::Uuid::new_v4().simple().to_string();
            }
            let _ = cfg.save(dir);
        }
        cfg
    }

    /// Atomic write (temp file + rename), then refresh the backup.
    pub fn save(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join("config.json.tmp");
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        // On disk before it replaces the old file, in case of a crash.
        file.sync_all()?;
        std::fs::rename(tmp, Self::path(dir))?;
        std::fs::copy(Self::path(dir), dir.join(BACKUP))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("jr-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn moves_old_settings_once() {
        let root = temp("move");
        let (old, new) = (root.join("old"), root.join("new"));
        std::fs::create_dir_all(old.join("taste")).unwrap();
        std::fs::write(old.join("taste/u.json"), "{}").unwrap();
        let mut cfg = Config::load(&old);
        cfg.last_server_url = Some("http://a".into());
        cfg.save(&old).unwrap();

        assert_eq!(shared_dir(new.clone(), old.clone()), new);
        assert_eq!(Config::load(&new).last_server_url.as_deref(), Some("http://a"));
        assert!(new.join("taste/u.json").exists());
        assert!(old.join(FILE).exists());

        // Once shared settings exist, the old folder no longer overrides them.
        cfg.last_server_url = Some("http://b".into());
        cfg.save(&old).unwrap();
        shared_dir(new.clone(), old);
        assert_eq!(Config::load(&new).last_server_url.as_deref(), Some("http://a"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn recovers_from_a_damaged_or_missing_file() {
        let dir = temp("recover");
        let mut cfg = Config::load(&dir);
        cfg.last_server_url = Some("http://a".into());
        cfg.save(&dir).unwrap();

        std::fs::write(Config::path(&dir), "{ not json").unwrap();
        assert_eq!(Config::load(&dir).last_server_url.as_deref(), Some("http://a"));
        assert!(dir.join("config.json.broken").exists());

        std::fs::remove_file(Config::path(&dir)).unwrap();
        assert_eq!(Config::load(&dir).device_id, cfg.device_id);
        assert!(Config::path(&dir).exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
