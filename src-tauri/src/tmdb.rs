//! TMDB search, used to show titles the Jellyfin library doesn't have yet.
//! The key (v3 API key or v4 read access token) lives in the keyring; poster
//! images are proxied through the `img://` scheme like Jellyfin's.

use serde::{Deserialize, Serialize};

use crate::error::{AppError, Result};

const API: &str = "https://api.themoviedb.org/3/";
pub const IMAGE_BASE: &str = "https://image.tmdb.org/t/p/";

#[derive(Clone)]
pub struct TmdbClient {
    http: reqwest::Client,
    key: String,
}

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

#[derive(Deserialize)]
struct Page {
    results: Vec<RawResult>,
}

#[derive(Deserialize)]
struct RawResult {
    id: u64,
    media_type: Option<String>,
    title: Option<String>,
    name: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    overview: Option<String>,
    poster_path: Option<String>,
    popularity: Option<f64>,
}

fn year(date: Option<&str>) -> Option<i32> {
    date.and_then(|d| d.get(..4)).and_then(|y| y.parse().ok())
}

/// Movies and shows from a `search/multi` page, without posterless noise.
fn parse(page: Page) -> Vec<TmdbItem> {
    page.results
        .into_iter()
        .filter_map(|r| {
            let media_type = r.media_type?;
            if media_type != "movie" && media_type != "tv" {
                return None;
            }
            let poster = r.poster_path.map(|p| p.trim_start_matches('/').to_owned()).filter(|p| is_image_file(p));
            poster.as_ref()?;
            Some(TmdbItem {
                tmdb_id: r.id,
                title: r.title.or(r.name)?,
                year: year(r.release_date.as_deref().or(r.first_air_date.as_deref())),
                overview: r.overview.filter(|o| !o.is_empty()),
                poster,
                popularity: r.popularity.unwrap_or(0.0),
                library_item_id: None,
                media_type,
            })
        })
        .collect()
}

/// TMDB image file names: letters/digits + `.jpg`/`.png`/`.webp`.
pub fn is_image_file(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else { return false };
    !stem.is_empty()
        && stem.len() <= 64
        && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && matches!(ext, "jpg" | "png" | "webp")
}

impl TmdbClient {
    pub fn new(http: reqwest::Client, key: String) -> Self {
        Self { http, key: key.trim().to_owned() }
    }

    /// v4 read access tokens are JWTs; v3 keys are 32 hex chars.
    fn request(&self, path: &str) -> reqwest::RequestBuilder {
        let req = self.http.get(format!("{API}{path}"));
        if self.key.starts_with("eyJ") { req.bearer_auth(&self.key) } else { req.query(&[("api_key", &self.key)]) }
    }

    async fn send(req: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let res = req.send().await?;
        match res.status() {
            s if s.is_success() => Ok(res),
            reqwest::StatusCode::UNAUTHORIZED => Err(AppError::Other("TMDB rejected the API key".into())),
            s => Err(AppError::Other(format!("TMDB error {s}"))),
        }
    }

    /// Check the key works.
    pub async fn verify(&self) -> Result<()> {
        Self::send(self.request("authentication")).await.map(|_| ())
    }

    pub async fn search(&self, query: &str) -> Result<Vec<TmdbItem>> {
        let req = self.request("search/multi").query(&[("query", query), ("include_adult", "false")]);
        Ok(parse(Self::send(req).await?.json().await?))
    }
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
}

fn image_name(v: &serde_json::Value, key: &str) -> Option<String> {
    v.get(key)?.as_str().map(|p| p.trim_start_matches('/').to_owned()).filter(|p| is_image_file(p))
}

fn parse_details(media_type: &str, v: &serde_json::Value) -> Option<TmdbDetails> {
    use serde_json::Value;
    let str_of = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
    let date = str_of("release_date").or_else(|| str_of("first_air_date"));
    let runtime = v
        .get("runtime")
        .and_then(Value::as_u64)
        .or_else(|| v.get("episode_run_time").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_u64))
        .filter(|m| *m > 0)
        .map(|m| m as u32);
    let mut videos: Vec<&Value> = v
        .pointer("/videos/results")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|x| x.get("site").and_then(Value::as_str) == Some("YouTube")).collect())
        .unwrap_or_default();
    // Official trailers first, then teasers; the sharpest first within each.
    let rank = |x: &&Value| {
        let kind = x.get("type").and_then(Value::as_str).unwrap_or("");
        let official = x.get("official").and_then(Value::as_bool).unwrap_or(false);
        let size = x.get("size").and_then(Value::as_u64).unwrap_or(0);
        ((if kind == "Trailer" { 0 } else if kind == "Teaser" { 1 } else { 2 }) * 2 + usize::from(!official), std::cmp::Reverse(size))
    };
    videos.sort_by_key(rank);
    let page = v.get("recommendations").cloned().and_then(|r| serde_json::from_value::<Page>(r).ok());
    Some(TmdbDetails {
        tmdb_id: v.get("id")?.as_u64()?,
        media_type: media_type.to_owned(),
        title: str_of("title").or_else(|| str_of("name"))?,
        year: year(date.as_deref()),
        overview: str_of("overview"),
        tagline: str_of("tagline"),
        runtime_minutes: runtime,
        rating: v.get("vote_average").and_then(Value::as_f64).filter(|r| *r > 0.0),
        genres: v
            .get("genres")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|g| g.get("name")?.as_str().map(str::to_owned)).collect())
            .unwrap_or_default(),
        poster: image_name(v, "poster_path"),
        backdrop: image_name(v, "backdrop_path"),
        cast: v
            .pointer("/credits/cast")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .take(20)
                    .filter_map(|c| {
                        Some(CastMember {
                            name: c.get("name")?.as_str()?.to_owned(),
                            character: c.get("character").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned),
                            profile: image_name(c, "profile_path"),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        directors: v
            .pointer("/credits/crew")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter(|c| c.get("job").and_then(Value::as_str) == Some("Director"))
                    .filter_map(|c| c.get("name")?.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        trailers: videos
            .iter()
            .filter_map(|x| x.get("key")?.as_str())
            .filter(|k| k.len() <= 20 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
            .map(|k| format!("https://www.youtube.com/watch?v={k}"))
            .take(3)
            .collect(),
        tvdb_id: v.pointer("/external_ids/tvdb_id").and_then(Value::as_i64),
        seasons: v
            .get("seasons")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|s| {
                        Some(Season {
                            number: s.get("season_number")?.as_i64()?,
                            name: s.get("name").and_then(Value::as_str).unwrap_or("Season").to_owned(),
                            episodes: s.get("episode_count").and_then(Value::as_i64),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        // Recommendation entries carry their media type.
        recommendations: page.map(parse).unwrap_or_default(),
        library_item_id: None,
    })
}

impl TmdbClient {
    pub async fn details(&self, media_type: &str, id: u64) -> Result<TmdbDetails> {
        if media_type != "movie" && media_type != "tv" {
            return Err(AppError::Other("unknown media type".into()));
        }
        let req = self
            .request(&format!("{media_type}/{id}"))
            .query(&[("append_to_response", "credits,videos,external_ids,recommendations")]);
        let v: serde_json::Value = Self::send(req).await?.json().await?;
        parse_details(media_type, &v).ok_or_else(|| AppError::Other("unexpected TMDB answer".into()))
    }

    /// Trending movies and shows, `window` = "day" or "week".
    pub async fn trending(&self, window: &str) -> Result<Vec<TmdbItem>> {
        if window != "day" && window != "week" {
            return Err(AppError::Other("window must be day or week".into()));
        }
        Ok(parse(Self::send(self.request(&format!("trending/all/{window}"))).await?.json().await?))
    }

    /// "More like this" for one title.
    pub async fn recommendations(&self, media_type: &str, id: u64) -> Result<Vec<TmdbItem>> {
        let v: serde_json::Value = Self::send(self.request(&format!("{media_type}/{id}/recommendations"))).await?.json().await?;
        // Entries here have media_type set, but default it just in case.
        let mut v = v;
        if let Some(a) = v.get_mut("results").and_then(|r| r.as_array_mut()) {
            for e in a {
                if e.get("media_type").is_none() {
                    e["media_type"] = media_type.into();
                }
            }
        }
        Ok(parse(serde_json::from_value(v)?))
    }
}

impl TmdbClient {
    /// Episode stills of one season: episode number → image file name.
    pub async fn season_stills(&self, tv_id: u64, season: i32) -> Result<std::collections::HashMap<i32, String>> {
        let v: serde_json::Value = Self::send(self.request(&format!("tv/{tv_id}/season/{season}"))).await?.json().await?;
        Ok(parse_stills(&v))
    }
}

fn parse_stills(v: &serde_json::Value) -> std::collections::HashMap<i32, String> {
    v["episodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let n = i32::try_from(e["episode_number"].as_i64()?).ok()?;
            let file = e["still_path"].as_str()?.trim_start_matches('/');
            is_image_file(file).then(|| (n, file.to_owned()))
        })
        .collect()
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

    #[test]
    fn season_stills_keep_valid_files() {
        let v = serde_json::json!({"episodes": [
            {"episode_number": 1, "still_path": "/abc.jpg"},
            {"episode_number": 2, "still_path": null},
            {"episode_number": 3, "still_path": "/../x.jpg"},
        ]});
        let stills = parse_stills(&v);
        assert_eq!(stills.len(), 1);
        assert_eq!(stills[&1], "abc.jpg");
    }

    #[test]
    fn parses_movies_and_shows_only() {
        let page: Page = serde_json::from_str(
            r#"{"results":[
              {"id":1,"media_type":"movie","title":"Dune","release_date":"2021-09-15","poster_path":"/a1.jpg","popularity":50.0},
              {"id":2,"media_type":"tv","name":"Arcane","first_air_date":"2021-11-06","poster_path":"/b2.jpg"},
              {"id":3,"media_type":"person","name":"Someone","poster_path":"/c.jpg"},
              {"id":4,"media_type":"movie","title":"No poster","poster_path":null}
            ]}"#,
        )
        .unwrap();
        let items = parse(page);
        assert_eq!(items.len(), 2);
        assert_eq!((items[0].title.as_str(), items[0].year, items[0].poster.as_deref()), ("Dune", Some(2021), Some("a1.jpg")));
        assert_eq!((items[1].media_type.as_str(), items[1].title.as_str()), ("tv", "Arcane"));
    }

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
    fn parses_details() {
        let v: serde_json::Value = serde_json::from_str(r#"{"id":7,"name":"Show","first_air_date":"2020-01-01",
          "episode_run_time":[42],"genres":[{"name":"Drama"}],"backdrop_path":"/bd.jpg",
          "videos":{"results":[{"site":"YouTube","type":"Teaser","key":"tease1","official":true},
                               {"site":"YouTube","type":"Trailer","key":"trail0","official":true,"size":360},
                               {"site":"YouTube","type":"Trailer","key":"trail1","official":true,"size":1080},
                               {"site":"Vimeo","type":"Trailer","key":"x"}]},
          "external_ids":{"tvdb_id":1234},"seasons":[{"season_number":1,"name":"Season 1","episode_count":8}],
          "recommendations":{"results":[{"id":9,"media_type":"tv","name":"Other","poster_path":"/p.jpg"}]}}"#).unwrap();
        let d = parse_details("tv", &v).unwrap();
        assert_eq!((d.title.as_str(), d.year, d.runtime_minutes, d.tvdb_id), ("Show", Some(2020), Some(42), Some(1234)));
        assert_eq!(d.trailers[0], "https://www.youtube.com/watch?v=trail1");
        assert_eq!(d.trailers[1], "https://www.youtube.com/watch?v=trail0");
        assert_eq!(d.trailers.len(), 3);
        assert_eq!((d.seasons.len(), d.recommendations.len()), (1, 1));
    }

    #[test]
    fn image_file_names() {
        assert!(is_image_file("kqjL17yufvn9OVLyXYpvtyrFfak.jpg"));
        assert!(!is_image_file("../x.jpg") && !is_image_file("a.svg") && !is_image_file(".jpg"));
    }
}
