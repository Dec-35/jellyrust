//! Explicit feedback on titles, per Jellyfin user: "like" (more like this:
//! always a recommendation seed) and "dislike" (not interested: never
//! suggested, never a seed).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::error::{AppError, Result};
use crate::history;
use crate::state::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Opinion {
    Like,
    Dislike,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub media_type: String,
    pub tmdb_id: u64,
    pub title: String,
    pub opinion: Opinion,
    pub at: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Taste {
    entries: HashMap<String, Entry>,
}

fn file(dir: &Path, user_id: &str) -> PathBuf {
    let safe: String = user_id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    dir.join("taste").join(format!("{safe}.json"))
}

impl Taste {
    pub fn load(dir: &Path, user_id: &str) -> Self {
        std::fs::read(file(dir, user_id)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path, user_id: &str) -> Result<()> {
        let path = file(dir, user_id);
        std::fs::create_dir_all(path.parent().expect("has parent"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn set(&mut self, entry: Entry) {
        self.entries.insert(history::key(&entry.media_type, entry.tmdb_id), entry);
    }

    pub fn clear(&mut self, key: &str) {
        self.entries.remove(key);
    }

    pub fn get(&self, key: &str) -> Option<Opinion> {
        self.entries.get(key).map(|e| e.opinion)
    }

    /// Liked titles, most recent first.
    pub fn liked(&self) -> Vec<Entry> {
        let mut v: Vec<Entry> = self.entries.values().filter(|e| e.opinion == Opinion::Like).cloned().collect();
        v.sort_by(|a, b| b.at.cmp(&a.at).then(a.tmdb_id.cmp(&b.tmdb_id)));
        v
    }

    /// Keys ("movie:1") of titles the user isn't interested in.
    pub fn disliked(&self) -> HashSet<String> {
        self.entries.iter().filter(|(_, e)| e.opinion == Opinion::Dislike).map(|(k, _)| k.clone()).collect()
    }
}

pub async fn load(state: &AppState) -> Taste {
    match crate::snapshots::current_user(state).await {
        Some(u) => Taste::load(&state.config_dir, &u),
        None => Taste::default(),
    }
}

fn check_media(media_type: &str) -> Result<()> {
    match media_type {
        "movie" | "tv" => Ok(()),
        _ => Err(AppError::Other(format!("unknown media type {media_type}"))),
    }
}

/// Set (or with `None`, clear) the user's opinion of a title.
#[tauri::command]
pub async fn set_opinion(
    state: State<'_, AppState>,
    media_type: String,
    tmdb_id: u64,
    title: String,
    opinion: Option<Opinion>,
) -> Result<()> {
    check_media(&media_type)?;
    let user = crate::snapshots::current_user(&state).await.ok_or(AppError::NotLoggedIn)?;
    {
        let _lock = state.history_lock.lock().await;
        let mut taste = Taste::load(&state.config_dir, &user);
        match opinion {
            Some(opinion) => taste.set(Entry { media_type, tmdb_id, title, opinion, at: history::now() }),
            None => taste.clear(&history::key(&media_type, tmdb_id)),
        }
        taste.save(&state.config_dir, &user)?;
    }
    // Recommendations change with it.
    *state.recommendations.lock().await = None;
    Ok(())
}

#[tauri::command]
pub async fn get_opinion(state: State<'_, AppState>, media_type: String, tmdb_id: u64) -> Result<Option<Opinion>> {
    Ok(load(&state).await.get(&history::key(&media_type, tmdb_id)))
}

/// Keys of everything the user isn't interested in (the UI hides them).
#[tauri::command]
pub async fn get_disliked(state: State<'_, AppState>) -> Result<Vec<String>> {
    Ok(load(&state).await.disliked().into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: u64, o: Opinion, at: i64) -> Entry {
        Entry { media_type: "movie".into(), tmdb_id: id, title: format!("m{id}"), opinion: o, at }
    }

    #[test]
    fn likes_and_dislikes() {
        let mut t = Taste::default();
        t.set(e(1, Opinion::Like, 10));
        t.set(e(2, Opinion::Like, 20));
        t.set(e(3, Opinion::Dislike, 30));
        assert_eq!(t.liked().iter().map(|e| e.tmdb_id).collect::<Vec<_>>(), vec![2, 1]);
        assert!(t.disliked().contains("movie:3"));
        t.set(e(3, Opinion::Like, 40)); // changing one's mind
        assert!(t.disliked().is_empty());
        t.clear("movie:3");
        assert_eq!(t.get("movie:3"), None);
    }
}
