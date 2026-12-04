//! Last-known copies of what the home screen shows (home rows, library
//! tabs, recommendations, trending), per Jellyfin user, so the app paints
//! instantly at startup and refreshes behind it. Plain JSON files in the
//! cache directory; losing them only costs a slower start.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::error::Result;
use crate::state::AppState;

/// What the front end may ask for.
const KEYS: [&str; 5] = ["home", "views", "recommendations", "trending-day", "trending-week"];

pub struct Snapshots {
    dir: PathBuf,
}

fn safe(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect()
}

impl Snapshots {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn user_dir(&self, user: &str) -> PathBuf {
        self.dir.join(safe(user))
    }

    fn path(&self, user: &str, key: &str) -> PathBuf {
        self.user_dir(user).join(format!("{}.json", safe(key)))
    }

    pub fn load(&self, user: &str, key: &str) -> Option<Value> {
        std::fs::read(self.path(user, key)).ok().and_then(|b| serde_json::from_slice(&b).ok())
    }

    /// Write in the background; failures are only logged.
    pub fn save<T: Serialize>(&self, user: &str, key: &str, value: &T) {
        let Ok(bytes) = serde_json::to_vec(value) else { return };
        let path = self.path(user, key);
        tauri::async_runtime::spawn_blocking(move || {
            if let Err(e) = write_atomic(&path, &bytes) {
                eprintln!("[snapshots] {}: {e}", path.display());
            }
        });
    }

    /// Forget everything stored for a user (sign-out).
    pub fn clear(&self, user: &str) {
        let _ = std::fs::remove_dir_all(self.user_dir(user));
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(path.parent().expect("has parent"))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

pub async fn current_user(state: &AppState) -> Option<String> {
    state.config.lock().await.session.as_ref().map(|s| s.user_id.clone())
}

/// Store a fresh result for the signed-in user.
pub async fn store<T: Serialize>(state: &AppState, key: &str, value: &T) {
    if let Some(user) = current_user(state).await {
        state.snapshots.save(&user, key, value);
    }
}

/// The last stored copy of `key`, if any (shown until fresh data arrives).
#[tauri::command]
pub async fn get_snapshot(state: State<'_, AppState>, key: String) -> Result<Option<Value>> {
    if !KEYS.contains(&key.as_str()) {
        return Ok(None);
    }
    Ok(current_user(&state).await.and_then(|u| state.snapshots.load(&u, &key)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_clear() {
        let dir = std::env::temp_dir().join(format!("jr-snap-{}", std::process::id()));
        let s = Snapshots::new(dir.clone());
        let path = s.path("u1", "home");
        write_atomic(&path, br#"{"a":1}"#).unwrap();
        assert_eq!(s.load("u1", "home"), Some(serde_json::json!({ "a": 1 })));
        assert_eq!(s.load("u2", "home"), None);
        assert!(s.path("../x", "../../etc").starts_with(&dir), "names are sanitised");
        s.clear("u1");
        assert_eq!(s.load("u1", "home"), None);
        std::fs::remove_dir_all(dir).ok();
    }
}
