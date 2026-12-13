//! Movie and show data from TMDB, as Seerr passes it on (`seerr`), and the
//! blending of recommendations. Posters come from TMDB's image host, which
//! needs no key.

use serde::Serialize;

pub const IMAGE_BASE: &str = "https://image.tmdb.org/t/p/";

/// A movie or show from TMDB.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TmdbItem {
    pub tmdb_id: u64,
    /// "movie" or "tv".
    pub media_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    /// File name under TMDB's image base (e.g. `abc.jpg`).
    pub poster: Option<String>,
    pub popularity: f64,
    /// Set when the library has it (the card then opens the library page).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library_item_id: Option<String>,
}

/// TMDB image file names: letters/digits + `.jpg`/`.png`/`.webp`.
pub fn is_image_file(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else { return false };
    !stem.is_empty()
        && stem.len() <= 64
        && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && matches!(ext, "jpg" | "png" | "webp")
}

/// Everything the TMDB detail page shows.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TmdbDetails {
    pub tmdb_id: u64,
    pub media_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub tagline: Option<String>,
    pub runtime_minutes: Option<u32>,
    pub rating: Option<f64>,
    pub genres: Vec<String>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub cast: Vec<CastMember>,
    pub directors: Vec<String>,
    /// YouTube trailer URLs, best first.
    pub trailers: Vec<String>,
    /// Sonarr works with TVDB ids.
    pub tvdb_id: Option<i64>,
    pub seasons: Vec<Season>,
    pub recommendations: Vec<TmdbItem>,
    /// Jellyfin item id when the library has it (set by the command).
    pub library_item_id: Option<String>,
    pub request: RequestInfo,
}

/// Where a title's request stands in Seerr.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestInfo {
    /// none, pending, approved, partial, available, declined, failed
    pub state: String,
    pub progress: Option<f64>,
    /// The user's own pending request, which they may withdraw.
    pub cancel_id: Option<i64>,
    pub requestable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CastMember {
    pub name: String,
    pub character: Option<String>,
    pub profile: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Season {
    pub number: i64,
    pub name: String,
    pub episodes: Option<i64>,
    /// none (can be requested), pending, approved, partial, available
    pub state: String,
}

/// Merge per-seed recommendation lists: titles suggested by several seeds,
/// and near the top of each list, rank first.
pub fn blend(lists: &[Vec<TmdbItem>], exclude: &dyn Fn(&TmdbItem) -> bool, limit: usize) -> Vec<TmdbItem> {
    let mut scores: std::collections::HashMap<(String, u64), (f64, TmdbItem)> = Default::default();
    for list in lists {
        for (rank, item) in list.iter().enumerate() {
            if exclude(item) {
                continue;
            }
            let entry = scores.entry((item.media_type.clone(), item.tmdb_id)).or_insert((0.0, item.clone()));
            entry.0 += 1.0 / (rank as f64 + 3.0);
        }
    }
    let mut ranked: Vec<_> = scores.into_values().collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.popularity.total_cmp(&a.1.popularity)));
    ranked.into_iter().take(limit).map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64) -> TmdbItem {
        TmdbItem {
            tmdb_id: id,
            media_type: "movie".into(),
            title: id.to_string(),
            year: None,
            overview: None,
            poster: None,
            popularity: 0.0,
            library_item_id: None,
        }
    }

    #[test]
    fn blend_prefers_shared_and_high_ranked() {
        let lists = vec![vec![item(1), item(2), item(3)], vec![item(3), item(4)]];
        let out = blend(&lists, &|i| i.tmdb_id == 4, 10);
        let ids: Vec<_> = out.iter().map(|i| i.tmdb_id).collect();
        assert_eq!(ids, vec![3, 1, 2]);
    }

    #[test]
    fn image_file_names() {
        assert!(is_image_file("kqjL17yufvn9OVLyXYpvtyrFfak.jpg"));
        assert!(!is_image_file("../x.jpg") && !is_image_file("a.svg") && !is_image_file(".jpg"));
    }
}
