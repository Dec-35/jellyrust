//! The app's own watch history, by TMDB id, per Jellyfin user. Jellyfin
//! forgets what was watched once a file is deleted, but recommendations
//! should still learn from it (watch tonight, delete tomorrow). Filled from
//! playback in this app and synced from Jellyfin's played items (which also
//! covers other clients, as long as the file still exists at sync time).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::Result;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// "movie" or "tv".
    pub media_type: String,
    pub tmdb_id: u64,
    pub title: String,
    /// Unix seconds.
    pub last_watched: i64,
}

impl Entry {
    pub fn key(&self) -> String {
        key(&self.media_type, self.tmdb_id)
    }
}

pub fn key(media_type: &str, tmdb_id: u64) -> String {
    format!("{media_type}:{tmdb_id}")
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct History {
    entries: HashMap<String, Entry>,
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Jellyfin dates (`2026-12-03T20:15:00.1234567Z`) → unix seconds (UTC).
pub fn parse_iso(s: &str) -> Option<i64> {
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13).unwrap_or(0), num(14..16).unwrap_or(0), num(17..19).unwrap_or(0));
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Days from civil (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hh * 3600 + mm * 60 + ss)
}

fn file(dir: &Path, user_id: &str) -> PathBuf {
    // User ids are hex; keep the name safe regardless.
    let safe: String = user_id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    dir.join("history").join(format!("{safe}.json"))
}

impl History {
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

    /// Add or refresh entries; returns how many are new to the history.
    pub fn merge(&mut self, entries: impl IntoIterator<Item = Entry>) -> usize {
        let mut added = 0;
        for e in entries {
            match self.entries.get_mut(&e.key()) {
                Some(old) => {
                    old.last_watched = old.last_watched.max(e.last_watched);
                    old.title = e.title;
                }
                None => {
                    self.entries.insert(e.key(), e);
                    added += 1;
                }
            }
        }
        added
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Recommendation seeds: the `recent` most recently watched, plus
    /// `older` picked at random from the rest so older taste still counts.
    pub fn seeds(&self, recent: usize, older: usize) -> Vec<Entry> {
        let mut all: Vec<&Entry> = self.entries.values().collect();
        all.sort_by(|a, b| b.last_watched.cmp(&a.last_watched).then(a.tmdb_id.cmp(&b.tmdb_id)));
        let mut out: Vec<Entry> = all.iter().take(recent).map(|e| (*e).clone()).collect();
        let mut rest: Vec<&Entry> = all.into_iter().skip(recent).collect();
        for _ in 0..older.min(rest.len()) {
            out.push(rest.swap_remove(fastrand::usize(..rest.len())).clone());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: u64, t: i64) -> Entry {
        Entry { media_type: "movie".into(), tmdb_id: id, title: format!("m{id}"), last_watched: t }
    }

    #[test]
    fn parses_jellyfin_dates() {
        assert_eq!(parse_iso("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso("2026-12-03T20:15:30.1234567Z"), Some(1_796_328_930));
        assert_eq!(parse_iso("2000-03-01"), Some(951_868_800));
        assert_eq!(parse_iso("garbage"), None);
    }

    #[test]
    fn merge_keeps_latest_and_counts_new() {
        let mut h = History::default();
        assert_eq!(h.merge([e(1, 10), e(2, 20)]), 2);
        assert_eq!(h.merge([e(1, 5), e(3, 1)]), 1);
        assert_eq!(h.entries["movie:1"].last_watched, 10);
        assert_eq!(h.merge([e(1, 50)]), 0);
        assert_eq!(h.entries["movie:1"].last_watched, 50);
    }

    #[test]
    fn seeds_take_recent_then_random_older() {
        let mut h = History::default();
        h.merge((1..=20).map(|i| e(i, i as i64)));
        let s = h.seeds(3, 2);
        assert_eq!(s.len(), 5);
        assert_eq!(s[..3].iter().map(|e| e.tmdb_id).collect::<Vec<_>>(), vec![20, 19, 18]);
        assert!(s[3..].iter().all(|e| e.tmdb_id <= 17));
    }

    #[test]
    fn saves_and_loads() {
        let dir = std::env::temp_dir().join(format!("jr-history-{}", std::process::id()));
        let mut h = History::default();
        h.merge([e(7, 70)]);
        h.save(&dir, "abc123").unwrap();
        assert!(History::load(&dir, "abc123").contains("movie:7"));
        assert_eq!(History::load(&dir, "other").len(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
