//! Seerr's JSON into the app's types.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use serde_json::Value;

use crate::tmdb::{CastMember, RequestInfo, Season, TmdbDetails, TmdbItem, is_image_file};

/// Request statuses (`MediaRequestStatus`).
pub const PENDING: i64 = 1;
pub const APPROVED: i64 = 2;
pub const DECLINED: i64 = 3;
pub const FAILED: i64 = 4;
pub const COMPLETED: i64 = 5;
/// Media statuses (`MediaStatus`).
const M_PENDING: i64 = 2;
const M_PROCESSING: i64 = 3;
const M_PARTIAL: i64 = 4;
pub const M_AVAILABLE: i64 = 5;

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn int(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_i64)
}

fn list<'a>(v: &'a Value, pointer: &str) -> impl Iterator<Item = &'a Value> {
    v.pointer(pointer).and_then(Value::as_array).into_iter().flatten()
}

fn image(v: &Value, key: &str) -> Option<String> {
    v.get(key)?.as_str().map(|p| p.trim_start_matches('/').to_owned()).filter(|p| is_image_file(p))
}

fn year(v: &Value) -> Option<i32> {
    let date = text(v, "releaseDate").or_else(|| text(v, "firstAirDate"))?;
    date.get(..4)?.parse().ok()
}

fn item(v: &Value, media_type: Option<&str>) -> Option<TmdbItem> {
    let media_type = text(v, "mediaType").or_else(|| media_type.map(str::to_owned))?;
    if media_type != "movie" && media_type != "tv" {
        return None;
    }
    let poster = image(v, "posterPath")?;
    Some(TmdbItem {
        tmdb_id: v.get("id")?.as_u64()?,
        title: text(v, "title").or_else(|| text(v, "name"))?,
        year: year(v),
        overview: text(v, "overview"),
        poster: Some(poster),
        popularity: v.get("popularity").and_then(Value::as_f64).unwrap_or(0.0),
        library_item_id: None,
        media_type,
    })
}

/// A page of search, trending or recommendation results, without people and
/// posterless noise.
pub fn results(v: &Value, media_type: Option<&str>) -> Vec<TmdbItem> {
    list(v, "/results").filter_map(|r| item(r, media_type)).collect()
}

/// Share downloaded, over everything downloading for this title.
pub fn progress(media: &Value) -> Option<f64> {
    let (size, left) = list(media, "/downloadStatus").fold((0.0, 0.0), |(size, left), d| {
        let of = |k: &str| d.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        (size + of("size"), left + of("sizeLeft"))
    });
    (size > 0.0).then(|| ((size - left) / size).clamp(0.0, 1.0))
}

/// The non-4K requests of a `mediaInfo`, oldest first.
fn requests(media: &Value) -> Vec<&Value> {
    let mut all: Vec<&Value> =
        list(media, "/requests").filter(|r| r.get("is4k").and_then(Value::as_bool) != Some(true)).collect();
    all.sort_by_key(|r| int(r, "id"));
    all
}

/// Where a title stands, from its `mediaInfo` (null when never requested).
/// `me`: the Seerr user, who may cancel their own pending request.
pub fn request_info(media: &Value, me: i64) -> RequestInfo {
    let requests = requests(media);
    let status = int(media, "status").unwrap_or(0);
    let has = |s: i64| requests.iter().any(|r| int(r, "status") == Some(s));
    let state = if status == M_AVAILABLE {
        "available"
    } else if has(PENDING) {
        "pending"
    } else if has(APPROVED) || status == M_PROCESSING {
        "approved"
    } else if status == M_PARTIAL {
        "partial"
    } else {
        match requests.last().and_then(|r| int(r, "status")) {
            Some(FAILED) => "failed",
            Some(DECLINED) => "declined",
            _ => "none",
        }
    };
    let cancel_id = requests
        .iter()
        .find(|r| int(r, "status") == Some(PENDING) && r.pointer("/requestedBy/id").and_then(Value::as_i64) == Some(me))
        .and_then(|r| int(r, "id"));
    RequestInfo { state: state.into(), progress: progress(media), cancel_id, requestable: matches!(state, "none" | "declined") }
}

/// Each season's own state; "none" ones can be requested.
fn season_states(media: &Value) -> HashMap<i64, &'static str> {
    let mut states = BTreeMap::new();
    for s in list(media, "/seasons") {
        let state = match int(s, "status") {
            Some(M_AVAILABLE) => "available",
            Some(M_PARTIAL) => "partial",
            Some(M_PROCESSING) => "approved",
            Some(M_PENDING) => "pending",
            _ => continue,
        };
        if let Some(n) = int(s, "seasonNumber") {
            states.insert(n, state);
        }
    }
    for r in requests(media) {
        let state = match int(r, "status") {
            Some(PENDING) => "pending",
            Some(APPROVED) => "approved",
            _ => continue,
        };
        for n in list(r, "/seasons").filter_map(|s| int(s, "seasonNumber")) {
            states.entry(n).or_insert(state);
        }
    }
    states.into_iter().collect()
}

/// YouTube trailers, trailers before teasers, sharpest first.
fn trailers(v: &Value) -> Vec<String> {
    let mut videos: Vec<&Value> = list(v, "/relatedVideos")
        .filter(|x| x.get("site").and_then(Value::as_str) == Some("YouTube"))
        .collect();
    videos.sort_by_key(|x| {
        let kind = match x.get("type").and_then(Value::as_str) {
            Some("Trailer") => 0,
            Some("Teaser") => 1,
            _ => 2,
        };
        (kind, std::cmp::Reverse(x.get("size").and_then(Value::as_u64).unwrap_or(0)))
    });
    videos
        .iter()
        .filter_map(|x| x.get("key")?.as_str())
        .filter(|k| k.len() <= 20 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .map(|k| format!("https://www.youtube.com/watch?v={k}"))
        .take(3)
        .collect()
}

/// `/movie/{id}` or `/tv/{id}`. Recommendations come from their own call.
pub fn details(media_type: &str, v: &Value, me: i64) -> Option<TmdbDetails> {
    let media = v.get("mediaInfo").unwrap_or(&Value::Null);
    let runtime = int(v, "runtime")
        .or_else(|| list(v, "/episodeRunTime").next().and_then(Value::as_i64))
        .and_then(|m| u32::try_from(m).ok())
        .filter(|m| *m > 0);
    let states = season_states(media);
    let seasons: Vec<Season> = list(v, "/seasons")
        .filter_map(|s| {
            let number = int(s, "seasonNumber")?;
            Some(Season {
                number,
                name: text(s, "name").unwrap_or_else(|| "Season".into()),
                episodes: int(s, "episodeCount"),
                state: states.get(&number).copied().unwrap_or("none").into(),
            })
        })
        .collect();
    let mut request = request_info(media, me);
    // A show can be requested as long as a season can.
    if media_type == "tv" {
        request.requestable = seasons.iter().any(|s| s.number > 0 && s.episodes != Some(0) && s.state == "none");
    }
    Some(TmdbDetails {
        tmdb_id: v.get("id")?.as_u64()?,
        media_type: media_type.to_owned(),
        title: text(v, "title").or_else(|| text(v, "name"))?,
        year: year(v),
        overview: text(v, "overview"),
        tagline: text(v, "tagline"),
        runtime_minutes: runtime,
        rating: v.get("voteAverage").and_then(Value::as_f64).filter(|r| *r > 0.0),
        genres: list(v, "/genres").filter_map(|g| text(g, "name")).collect(),
        poster: image(v, "posterPath"),
        backdrop: image(v, "backdropPath"),
        cast: list(v, "/credits/cast")
            .take(20)
            .filter_map(|c| {
                Some(CastMember { name: text(c, "name")?, character: text(c, "character"), profile: image(c, "profilePath") })
            })
            .collect(),
        directors: list(v, "/credits/crew")
            .filter(|c| c.get("job").and_then(Value::as_str) == Some("Director"))
            .filter_map(|c| text(c, "name"))
            .collect(),
        trailers: trailers(v),
        tvdb_id: v.pointer("/externalIds/tvdbId").and_then(Value::as_i64),
        seasons,
        recommendations: Vec::new(),
        library_item_id: None,
        request,
    })
}

/// Episode number → still file, from `/tv/{id}/season/{n}`.
pub fn stills(v: &Value) -> HashMap<i32, String> {
    list(v, "/episodes")
        .filter_map(|e| Some((i32::try_from(int(e, "episodeNumber")?).ok()?, image(e, "stillPath")?)))
        .collect()
}

/// One of the user's requests (`/request`), which carries ids only.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: i64,
    pub media_type: String,
    pub tmdb_id: u64,
    /// pending, approved, partial, available, declined, failed
    pub state: String,
    pub progress: Option<f64>,
    pub seasons: Vec<i64>,
    pub created_at: Option<String>,
}

pub fn entries(v: &Value) -> Vec<Entry> {
    list(v, "/results")
        .filter_map(|r| {
            let media = r.get("media")?;
            let state = match int(r, "status")? {
                PENDING => "pending",
                DECLINED => "declined",
                FAILED => "failed",
                COMPLETED => "available",
                _ => match int(media, "status") {
                    Some(M_AVAILABLE) => "available",
                    Some(M_PARTIAL) => "partial",
                    _ => "approved",
                },
            };
            Some(Entry {
                id: int(r, "id")?,
                media_type: text(r, "type").or_else(|| text(media, "mediaType"))?,
                tmdb_id: media.get("tmdbId")?.as_u64()?,
                state: state.into(),
                progress: if state == "approved" || state == "partial" { progress(media) } else { None },
                seasons: list(r, "/seasons").filter_map(|s| int(s, "seasonNumber")).collect(),
                created_at: text(r, "createdAt"),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn results_keep_movies_and_shows_with_posters() {
        let v = json!({"results":[
            {"id":1,"mediaType":"movie","title":"Dune","releaseDate":"2021-09-15","posterPath":"/a1.jpg","popularity":50.0},
            {"id":2,"mediaType":"tv","name":"Arcane","firstAirDate":"2021-11-06","posterPath":"/b2.jpg"},
            {"id":3,"mediaType":"person","name":"Someone","posterPath":"/c.jpg"},
            {"id":4,"mediaType":"movie","title":"No poster","posterPath":null}
        ]});
        let items = results(&v, None);
        assert_eq!(items.len(), 2);
        assert_eq!((items[0].title.as_str(), items[0].year, items[0].poster.as_deref()), ("Dune", Some(2021), Some("a1.jpg")));
        assert_eq!((items[1].media_type.as_str(), items[1].title.as_str()), ("tv", "Arcane"));
    }

    #[test]
    fn show_details_and_season_states() {
        let v = json!({
            "id":7,"name":"Show","firstAirDate":"2020-01-01","episodeRunTime":[42],"genres":[{"name":"Drama"}],
            "backdropPath":"/bd.jpg","voteAverage":8.1,
            "credits":{"cast":[{"name":"A","character":"B","profilePath":"/p.jpg"}],"crew":[{"job":"Director","name":"D"}]},
            "relatedVideos":[{"site":"YouTube","type":"Teaser","key":"tease1"},
                             {"site":"YouTube","type":"Trailer","key":"trail0","size":360},
                             {"site":"YouTube","type":"Trailer","key":"trail1","size":1080},
                             {"site":"Vimeo","type":"Trailer","key":"x"}],
            "externalIds":{"tvdbId":1234},
            "seasons":[{"seasonNumber":0,"episodeCount":3},{"seasonNumber":1,"episodeCount":8},
                       {"seasonNumber":2,"episodeCount":8},{"seasonNumber":3,"episodeCount":8}],
            "mediaInfo":{"status":4,"seasons":[{"seasonNumber":1,"status":5}],
                "requests":[{"id":9,"status":1,"is4k":false,"requestedBy":{"id":5},"seasons":[{"seasonNumber":2}]}]}
        });
        let d = details("tv", &v, 5).unwrap();
        assert_eq!((d.title.as_str(), d.year, d.runtime_minutes, d.tvdb_id), ("Show", Some(2020), Some(42), Some(1234)));
        assert_eq!(d.trailers[..2], ["https://www.youtube.com/watch?v=trail1", "https://www.youtube.com/watch?v=trail0"]);
        assert_eq!((d.cast.len(), d.directors.as_slice()), (1, &["D".to_owned()][..]));
        let states: Vec<_> = d.seasons.iter().map(|s| s.state.as_str()).collect();
        assert_eq!(states, ["none", "available", "pending", "none"]);
        assert_eq!((d.request.state.as_str(), d.request.cancel_id, d.request.requestable), ("pending", Some(9), true));
        assert_eq!(details("tv", &v, 6).unwrap().request.cancel_id, None, "someone else's request");
    }

    #[test]
    fn movie_request_states() {
        let of = |media: Value| {
            let r = request_info(&media, 1);
            (r.state, r.requestable)
        };
        let req = |s: i64| json!({"status": 1, "requests": [{"id": 1, "status": s}]});
        assert_eq!(of(Value::Null), ("none".into(), true));
        assert_eq!(of(req(DECLINED)), ("declined".into(), true));
        assert_eq!(of(req(FAILED)), ("failed".into(), false));
        assert_eq!(of(req(APPROVED)), ("approved".into(), false));
        assert_eq!(of(json!({"status": 5})), ("available".into(), false));
        // A 4K request doesn't count: this app requests the normal version.
        assert_eq!(of(json!({"status": 1, "requests": [{"id": 1, "status": 1, "is4k": true}]})), ("none".into(), true));
        let downloading = json!({"status": 3, "downloadStatus": [{"size": 100.0, "sizeLeft": 25.0}]});
        assert_eq!(request_info(&downloading, 1).progress, Some(0.75));
    }

    #[test]
    fn request_list() {
        let v = json!({"results":[
            {"id":1,"status":2,"type":"movie","createdAt":"2026-12-01","media":{"tmdbId":10,"status":5}},
            {"id":2,"status":1,"type":"tv","seasons":[{"seasonNumber":3}],"media":{"tmdbId":11,"status":2}}
        ]});
        let e = entries(&v);
        assert_eq!((e[0].state.as_str(), e[1].state.as_str(), e[1].seasons.as_slice()), ("available", "pending", &[3][..]));
    }

    #[test]
    fn season_stills_keep_valid_files() {
        let v = json!({"episodes": [
            {"episodeNumber": 1, "stillPath": "/abc.jpg"},
            {"episodeNumber": 2, "stillPath": null},
            {"episodeNumber": 3, "stillPath": "/../x.jpg"},
        ]});
        assert_eq!(stills(&v), HashMap::from([(1, "abc.jpg".to_owned())]));
    }
}
