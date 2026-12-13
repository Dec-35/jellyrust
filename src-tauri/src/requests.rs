//! Titles the user asked for from this app (a Seerr request, or a release
//! picked in an interactive search), per Jellyfin user. Arriving in the
//! library triggers a notification, and so does a declined request.

use std::collections::HashMap;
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
    /// The Seerr request, if it was asked for there.
    #[serde(default)]
    pub request_id: Option<i64>,
    /// Still waiting for an administrator.
    #[serde(default)]
    pub awaiting_approval: bool,
    /// The library had the show already (more seasons were asked for), so
    /// only Seerr can tell when they're here.
    #[serde(default)]
    pub was_owned: bool,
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

#[derive(Debug, Default)]
pub struct Changes {
    pub arrived: Vec<Request>,
    pub declined: Vec<Request>,
    /// Something to save.
    pub dirty: bool,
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

    /// Drop the record of a withdrawn Seerr request.
    pub fn remove_request(&mut self, request_id: i64) -> bool {
        let before = self.items.len();
        self.items.retain(|o| o.request_id != Some(request_id));
        self.items.len() != before
    }

    /// Bring pending records up to date with the library (`owned`: key →
    /// Jellyfin item id) and with Seerr's list (`seerr`: request id → state,
    /// and whether that list is complete).
    pub fn update(
        &mut self,
        owned: &HashMap<String, String>,
        seerr: Option<(&HashMap<i64, String>, bool)>,
        now: i64,
    ) -> Changes {
        let mut changes = Changes::default();
        let mut gone = Vec::new();
        for r in self.items.iter_mut().filter(|r| r.arrived_at.is_none()) {
            let in_seerr = r.request_id.zip(seerr);
            let state = in_seerr.and_then(|(id, (states, _))| states.get(&id)).map(String::as_str);
            match state {
                Some("declined") => {
                    changes.declined.push(r.clone());
                    gone.push(r.key());
                    continue;
                }
                // Withdrawn or deleted in Seerr.
                None if in_seerr.is_some_and(|(_, (_, complete))| complete) => {
                    gone.push(r.key());
                    continue;
                }
                Some(s) => {
                    changes.dirty |= r.awaiting_approval != (s == "pending");
                    r.awaiting_approval = s == "pending";
                }
                None => {}
            }
            let here = owned.get(&r.key());
            let arrived = if r.was_owned { state == Some("available") } else { here.is_some() };
            if arrived {
                r.arrived_at = Some(now);
                r.item_id = here.cloned();
                changes.arrived.push(r.clone());
            }
        }
        changes.dirty |= !gone.is_empty() || !changes.arrived.is_empty();
        self.items.retain(|r| !gone.contains(&r.key()));
        changes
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
            request_id: None,
            awaiting_approval: false,
            was_owned: false,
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
        let arrived = q.update(&owned, None, 400).arrived;
        assert_eq!(arrived.len(), 1);
        assert_eq!(arrived[0].item_id.as_deref(), Some("abc"));
        assert!(q.update(&owned, None, 500).arrived.is_empty(), "only once");
        assert_eq!(q.pending().count(), 1);
        // Newest activity first; arrived ones expire after two weeks.
        assert_eq!(q.visible(1_000).iter().map(|r| r.tmdb_id).collect::<Vec<_>>(), vec![2, 1]);
        assert_eq!(q.visible(400 + SHOW_ARRIVED_SECS).iter().map(|r| r.tmdb_id).collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn follows_seerr() {
        let asked = |id: u64, was_owned| Request { request_id: Some(id as i64), awaiting_approval: true, was_owned, ..r(id, 100) };
        let mut q = Requests::default();
        q.add(asked(1, false)); // declined
        q.add(asked(2, false)); // withdrawn elsewhere
        q.add(asked(3, true)); // more seasons of a show already here
        q.add(r(4, 100)); // interactive search: Seerr knows nothing of it
        let owned = HashMap::from([("movie:3".to_owned(), "abc".to_owned())]);
        let states = HashMap::from([(1, "declined".to_owned()), (3, "approved".to_owned())]);

        let c = q.update(&owned, Some((&states, false)), 200);
        assert_eq!(c.declined.iter().map(|r| r.tmdb_id).collect::<Vec<_>>(), vec![1]);
        assert!(c.arrived.is_empty(), "being in the library doesn't mean the new seasons are");
        assert_eq!(q.items.len(), 3, "an incomplete list removes nothing it lacks");
        assert!(!q.items.iter().find(|r| r.tmdb_id == 3).unwrap().awaiting_approval);

        let states = HashMap::from([(3, "available".to_owned())]);
        let c = q.update(&owned, Some((&states, true)), 300);
        assert_eq!(c.arrived.iter().map(|r| r.tmdb_id).collect::<Vec<_>>(), vec![3]);
        assert_eq!(q.items.iter().map(|r| r.tmdb_id).collect::<Vec<_>>(), vec![3, 4]);
    }
}
