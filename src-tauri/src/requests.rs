//! Titles the user asked Radarr/Sonarr for from this app, per Jellyfin
//! user. They show on the Downloads page until they arrive in the library,
//! and arriving triggers a notification.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;

/// Arrived titles stay listed this long.
const SHOW_ARRIVED_SECS: i64 = 14 * 86_400;
/// Requests that never arrive are dropped after this long.
const FORGET_SECS: i64 = 90 * 86_400;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    /// "movie" or "tv".
    pub media_type: String,
    pub tmdb_id: u64,
    /// TMDB id for Radarr, TVDB id for Sonarr.
    pub arr_id: i64,
    pub title: String,
    pub poster: Option<String>,
    pub year: Option<i32>,
    /// Unix seconds.
    pub requested_at: i64,
    pub arrived_at: Option<i64>,
    /// Jellyfin item once it arrived.
    pub item_id: Option<String>,
}

impl Request {
    pub fn key(&self) -> String {
        crate::history::key(&self.media_type, self.tmdb_id)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Requests {
    items: Vec<Request>,
}

fn file(dir: &Path, user_id: &str) -> PathBuf {
    let safe: String = user_id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    dir.join("requests").join(format!("{safe}.json"))
}

impl Requests {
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

    /// Record a request (again): a repeated one moves back to "waiting".
    pub fn add(&mut self, r: Request) {
        self.items.retain(|o| o.key() != r.key());
        self.items.push(r);
    }

    pub fn remove(&mut self, key: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|o| o.key() != key);
        self.items.len() != before
    }

    /// Still waiting for these.
    pub fn pending(&self) -> impl Iterator<Item = &Request> {
        self.items.iter().filter(|r| r.arrived_at.is_none())
    }

    /// Mark pending requests found in the library (`owned`: key → Jellyfin
    /// item id). Returns the ones that just arrived.
    pub fn mark_arrived(&mut self, owned: &std::collections::HashMap<String, String>, now: i64) -> Vec<Request> {
        let mut arrived = Vec::new();
        for r in self.items.iter_mut().filter(|r| r.arrived_at.is_none()) {
            if let Some(id) = owned.get(&r.key()) {
                r.arrived_at = Some(now);
                r.item_id = Some(id.clone());
                arrived.push(r.clone());
            }
        }
        arrived
    }

    /// What the Downloads page lists, newest first; drops stale entries.
    pub fn visible(&mut self, now: i64) -> Vec<Request> {
        self.items.retain(|r| match r.arrived_at {
            Some(t) => now - t < SHOW_ARRIVED_SECS,
            None => now - r.requested_at < FORGET_SECS,
        });
        let mut v = self.items.clone();
        v.sort_by(|a, b| b.arrived_at.unwrap_or(b.requested_at).cmp(&a.arrived_at.unwrap_or(a.requested_at)));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn r(id: u64, at: i64) -> Request {
        Request {
            media_type: "movie".into(),
            tmdb_id: id,
            arr_id: id as i64,
            title: format!("m{id}"),
            poster: None,
            year: None,
            requested_at: at,
            arrived_at: None,
            item_id: None,
        }
    }

    #[test]
    fn arrival_and_expiry() {
        let mut q = Requests::default();
        q.add(r(1, 100));
        q.add(r(2, 200));
        q.add(r(1, 300)); // re-request replaces
        assert_eq!(q.items.len(), 2);
        let owned = HashMap::from([("movie:2".to_owned(), "abc".to_owned())]);
        let arrived = q.mark_arrived(&owned, 400);
        assert_eq!(arrived.len(), 1);
        assert_eq!(arrived[0].item_id.as_deref(), Some("abc"));
        assert!(q.mark_arrived(&owned, 500).is_empty(), "only once");
        assert_eq!(q.pending().count(), 1);
        // Newest activity first; arrived ones expire after two weeks.
        assert_eq!(q.visible(1_000).iter().map(|r| r.tmdb_id).collect::<Vec<_>>(), vec![2, 1]);
        assert_eq!(q.visible(400 + SHOW_ARRIVED_SECS).iter().map(|r| r.tmdb_id).collect::<Vec<_>>(), vec![1]);
    }
}
