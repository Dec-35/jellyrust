//! Radarr (movies) and Sonarr (shows) v3 APIs: add a title from its TMDB /
//! TVDB id (with an automatic search), interactive release search + grab,
//! and download status. URLs and defaults live in config, keys in the keyring.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{AppError, Result};

/// Interactive searches query every indexer; they can take a while.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    Radarr,
    Sonarr,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Service::Radarr => "Radarr",
            Service::Sonarr => "Sonarr",
        }
    }
    pub fn key_account(self) -> &'static str {
        match self {
            Service::Radarr => "radarr:api-key",
            Service::Sonarr => "sonarr:api-key",
        }
    }
    /// Which service handles a TMDB media type.
    pub fn for_media(media_type: &str) -> Result<Self> {
        match media_type {
            "movie" => Ok(Service::Radarr),
            "tv" => Ok(Service::Sonarr),
            _ => Err(AppError::Other(format!("unknown media type {media_type}"))),
        }
    }
}

/// Per-service settings (non-secret).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArrConfig {
    pub url: String,
    pub quality_profile_id: Option<i64>,
    pub root_folder: Option<String>,
}

impl ArrConfig {
    pub fn ready(&self) -> bool {
        !self.url.is_empty() && self.quality_profile_id.is_some() && self.root_folder.is_some()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArrOptions {
    pub version: String,
    pub quality_profiles: Vec<NamedId>,
    pub root_folders: Vec<RootFolder>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedId {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RootFolder {
    pub path: String,
    #[serde(default)]
    pub free_space: Option<u64>,
}

/// A title as Radarr/Sonarr knows it.
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArrState {
    /// Radarr movie id / Sonarr series id once added.
    pub id: Option<i64>,
    pub monitored: bool,
    /// Movie file present / all monitored episodes present.
    pub complete: bool,
    /// Sonarr: episodes on disk vs. monitored ("12/24").
    pub episodes: Option<(i64, i64)>,
    pub downloads: Vec<Download>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub title: String,
    /// 0..=1
    pub progress: f64,
    pub status: String,
    pub time_left: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub guid: String,
    pub indexer_id: i64,
    pub title: String,
    pub indexer: String,
    pub protocol: String,
    pub quality: String,
    pub size: u64,
    pub age_hours: f64,
    pub seeders: Option<i64>,
    pub leechers: Option<i64>,
    pub custom_format_score: i64,
    pub languages: Vec<String>,
    pub rejected: bool,
    pub rejections: Vec<String>,
    /// Sonarr: season pack vs. single episodes.
    pub full_season: bool,
}

/// A disk as Radarr/Sonarr see it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub path: String,
    pub label: String,
    pub free: u64,
    pub total: u64,
}

/// Disks that hold one of the root folders (the mount with the longest
/// matching path for each); every disk when there are no root folders.
pub fn library_disks(disks: Vec<Disk>, roots: &[String]) -> Vec<Disk> {
    if roots.is_empty() {
        return disks;
    }
    let mut out: Vec<Disk> = vec![];
    for root in roots {
        let best = disks
            .iter()
            .filter(|d| {
                let p = d.path.trim_end_matches('/');
                root == p || root.starts_with(&format!("{p}/")) || p.is_empty()
            })
            .max_by_key(|d| d.path.len());
        if let Some(d) = best {
            if !out.iter().any(|o| o.path == d.path) {
                out.push(d.clone());
            }
        }
    }
    out
}

/// `http(s)://host[:port][/base]` without a trailing slash.
pub fn normalize_url(raw: &str) -> Result<String> {
    let raw = raw.trim().trim_end_matches('/');
    let with_scheme = if raw.contains("://") { raw.to_owned() } else { format!("http://{raw}") };
    let url = url::Url::parse(&with_scheme).map_err(|e| AppError::Other(format!("invalid URL: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(AppError::Other("URL must be http(s)://host[:port]".into()));
    }
    Ok(with_scheme)
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().or_else(|| x.get("reason").and_then(Value::as_str)).or_else(|| x.get("name").and_then(Value::as_str)))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn parse_release(v: &Value) -> Option<Release> {
    Some(Release {
        guid: v.get("guid")?.as_str()?.to_owned(),
        indexer_id: v.get("indexerId")?.as_i64()?,
        title: v.get("title").and_then(Value::as_str).unwrap_or_default().to_owned(),
        indexer: v.get("indexer").and_then(Value::as_str).unwrap_or_default().to_owned(),
        protocol: v.get("protocol").and_then(Value::as_str).unwrap_or_default().to_owned(),
        quality: v.pointer("/quality/quality/name").and_then(Value::as_str).unwrap_or("Unknown").to_owned(),
        size: v.get("size").and_then(Value::as_u64).unwrap_or(0),
        age_hours: v.get("ageHours").and_then(Value::as_f64).unwrap_or(0.0),
        seeders: v.get("seeders").and_then(Value::as_i64),
        leechers: v.get("leechers").and_then(Value::as_i64),
        custom_format_score: v.get("customFormatScore").and_then(Value::as_i64).unwrap_or(0),
        languages: strings(v.get("languages").unwrap_or(&Value::Null)),
        rejected: v.get("rejected").and_then(Value::as_bool).unwrap_or(false),
        rejections: strings(v.get("rejections").unwrap_or(&Value::Null)),
        full_season: v.get("fullSeason").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn parse_download(v: &Value) -> Option<Download> {
    let size = v.get("size").and_then(Value::as_f64).unwrap_or(0.0);
    let left = v.get("sizeleft").and_then(Value::as_f64).unwrap_or(0.0);
    Some(Download {
        title: v.get("title")?.as_str()?.to_owned(),
        progress: if size > 0.0 { ((size - left) / size).clamp(0.0, 1.0) } else { 0.0 },
        status: v
            .get("trackedDownloadState")
            .or_else(|| v.get("status"))
            .and_then(Value::as_str)
            .unwrap_or("queued")
            .to_owned(),
        time_left: v.get("timeleft").and_then(Value::as_str).map(str::to_owned),
    })
}

#[derive(Clone)]
pub struct ArrClient {
    http: reqwest::Client,
    service: Service,
    base: String,
    key: String,
}

impl ArrClient {
    pub fn new(http: reqwest::Client, service: Service, base: &str, key: &str) -> Result<Self> {
        Ok(Self { http, service, base: normalize_url(base)?, key: key.trim().to_owned() })
    }

    fn req(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http.request(method, format!("{}/api/v3/{path}", self.base)).header("X-Api-Key", &self.key)
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> Result<Value> {
        let res = req.send().await.map_err(|e| AppError::Other(format!("{}: {e}", self.service.name())))?;
        let status = res.status();
        let body: Value = res.json().await.unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(body);
        }
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(AppError::Other(format!("{} rejected the API key", self.service.name())));
        }
        // Validation errors come back as [{errorMessage}] or {message}.
        let msg = body
            .as_array()
            .and_then(|a| a.first())
            .and_then(|e| e.get("errorMessage"))
            .or_else(|| body.get("message"))
            .and_then(Value::as_str)
            .map_or_else(|| status.to_string(), str::to_owned);
        Err(AppError::Other(format!("{}: {msg}", self.service.name())))
    }

    async fn get(&self, path: &str) -> Result<Value> {
        self.send(self.req(reqwest::Method::GET, path)).await
    }

    /// Check the URL/key and list what the user can pick as defaults.
    pub async fn options(&self) -> Result<ArrOptions> {
        let status = self.get("system/status").await?;
        let app = status.get("appName").and_then(Value::as_str).unwrap_or_default();
        if !app.eq_ignore_ascii_case(self.service.name()) {
            return Err(AppError::Other(format!("that URL is {app}, not {}", self.service.name())));
        }
        let (profiles, folders) = tokio::try_join!(self.get("qualityprofile"), self.get("rootfolder"))?;
        Ok(ArrOptions {
            version: status.get("version").and_then(Value::as_str).unwrap_or_default().to_owned(),
            quality_profiles: serde_json::from_value(profiles)?,
            root_folders: serde_json::from_value(folders)?,
        })
    }

    /// Disks holding this instance's root folders.
    pub async fn disks(&self) -> Result<Vec<Disk>> {
        let (space, roots) = tokio::try_join!(self.get("diskspace"), self.get("rootfolder"))?;
        let disks = space
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|d| {
                        let total = d.get("totalSpace")?.as_u64()?;
                        (total > 0).then(|| Disk {
                            path: d.get("path").and_then(Value::as_str).unwrap_or_default().to_owned(),
                            label: d.get("label").and_then(Value::as_str).unwrap_or_default().to_owned(),
                            free: d.get("freeSpace").and_then(Value::as_u64).unwrap_or(0),
                            total,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let roots: Vec<String> = roots
            .as_array()
            .map(|a| a.iter().filter_map(|r| r.get("path")?.as_str().map(|p| p.trim_end_matches('/').to_owned())).collect())
            .unwrap_or_default();
        Ok(library_disks(disks, &roots))
    }

    /// The title in this instance, if added. `id` is the TMDB id (Radarr)
    /// or TVDB id (Sonarr).
    async fn find(&self, id: i64) -> Result<Option<Value>> {
        let path = match self.service {
            Service::Radarr => format!("movie?tmdbId={id}"),
            Service::Sonarr => format!("series?tvdbId={id}"),
        };
        Ok(self.get(&path).await?.as_array().and_then(|a| a.first().cloned()))
    }

    /// Radarr/Sonarr id of a title (TMDB id for Radarr, TVDB id for Sonarr).
    pub async fn id_of(&self, id: i64) -> Result<Option<i64>> {
        Ok(self.find(id).await?.and_then(|v| v.get("id").and_then(Value::as_i64)))
    }

    /// Sonarr episode id from series id + season/episode numbers.
    pub async fn episode_id(&self, series_id: i64, season: i64, episode: i64) -> Result<Option<i64>> {
        let list = self.get(&format!("episode?seriesId={series_id}&seasonNumber={season}")).await?;
        Ok(list.as_array().and_then(|a| {
            a.iter()
                .find(|e| e.get("episodeNumber").and_then(Value::as_i64) == Some(episode))
                .and_then(|e| e.get("id").and_then(Value::as_i64))
        }))
    }

    pub async fn state(&self, id: i64) -> Result<ArrState> {
        let Some(item) = self.find(id).await? else { return Ok(ArrState::default()) };
        let arr_id = item.get("id").and_then(Value::as_i64);
        let queue = match (self.service, arr_id) {
            (Service::Radarr, Some(i)) => self.get(&format!("queue/details?movieId={i}")).await?,
            (Service::Sonarr, Some(i)) => self.get(&format!("queue/details?seriesId={i}")).await?,
            _ => Value::Null,
        };
        let downloads = queue.as_array().map(|a| a.iter().filter_map(parse_download).collect()).unwrap_or_default();
        let (complete, episodes) = match self.service {
            Service::Radarr => (item.get("hasFile").and_then(Value::as_bool).unwrap_or(false), None),
            Service::Sonarr => {
                let have = item.pointer("/statistics/episodeFileCount").and_then(Value::as_i64).unwrap_or(0);
                let want = item.pointer("/statistics/episodeCount").and_then(Value::as_i64).unwrap_or(0);
                (want > 0 && have >= want, Some((have, want)))
            }
        };
        Ok(ArrState {
            id: arr_id,
            monitored: item.get("monitored").and_then(Value::as_bool).unwrap_or(false),
            complete,
            episodes,
            downloads,
        })
    }

    /// Add the title (if needed) with the configured defaults. `search`
    /// starts an automatic search. Returns the Radarr/Sonarr id.
    pub async fn add(&self, id: i64, cfg: &ArrConfig, search: bool) -> Result<i64> {
        if let Some(existing) = self.find(id).await? {
            let arr_id = existing.get("id").and_then(Value::as_i64).ok_or_else(|| AppError::Other("missing id".into()))?;
            if search {
                let cmd = match self.service {
                    Service::Radarr => json!({ "name": "MoviesSearch", "movieIds": [arr_id] }),
                    Service::Sonarr => json!({ "name": "SeriesSearch", "seriesId": arr_id }),
                };
                self.send(self.req(reqwest::Method::POST, "command").json(&cmd)).await?;
            }
            return Ok(arr_id);
        }
        let (Some(profile), Some(root)) = (cfg.quality_profile_id, cfg.root_folder.as_deref()) else {
            return Err(AppError::Other(format!("pick a quality profile and root folder for {} in Settings", self.service.name())));
        };
        let (lookup_path, body_path) = match self.service {
            Service::Radarr => (format!("movie/lookup/tmdb?tmdbId={id}"), "movie"),
            Service::Sonarr => (format!("series/lookup?term=tvdb:{id}"), "series"),
        };
        let lookup = self.get(&lookup_path).await?;
        // Sonarr's lookup returns a list, Radarr's a single movie.
        let mut body = if lookup.is_array() { lookup.as_array().and_then(|a| a.first().cloned()) } else { Some(lookup) }
            .filter(|v| v.is_object())
            .ok_or_else(|| AppError::Other(format!("{} couldn't find this title", self.service.name())))?;
        let obj = body.as_object_mut().expect("object");
        obj.insert("qualityProfileId".into(), json!(profile));
        obj.insert("rootFolderPath".into(), json!(root));
        obj.insert("monitored".into(), json!(true));
        match self.service {
            Service::Radarr => {
                obj.insert("minimumAvailability".into(), json!("released"));
                obj.insert("addOptions".into(), json!({ "searchForMovie": search, "monitor": "movieOnly" }));
            }
            Service::Sonarr => {
                obj.insert("seasonFolder".into(), json!(true));
                obj.insert("addOptions".into(), json!({ "monitor": "all", "searchForMissingEpisodes": search }));
            }
        }
        let added = self.send(self.req(reqwest::Method::POST, body_path).json(&body)).await?;
        added.get("id").and_then(Value::as_i64).ok_or_else(|| AppError::Other("no id in response".into()))
    }

    /// Interactive search: every release the indexers offer, with
    /// Radarr/Sonarr's verdicts. Sonarr searches one season.
    pub async fn releases(&self, arr_id: i64, season: Option<i64>) -> Result<Vec<Release>> {
        let path = match (self.service, season) {
            (Service::Radarr, _) => format!("release?movieId={arr_id}"),
            (Service::Sonarr, Some(s)) => format!("release?seriesId={arr_id}&seasonNumber={s}"),
            (Service::Sonarr, None) => return Err(AppError::Other("pick a season".into())),
        };
        let list = self.send(self.req(reqwest::Method::GET, &path).timeout(RELEASE_TIMEOUT)).await?;
        Ok(list.as_array().map(|a| a.iter().filter_map(parse_release).collect()).unwrap_or_default())
    }

    /// Send a release from the last interactive search to the download client.
    pub async fn grab(&self, guid: &str, indexer_id: i64) -> Result<()> {
        let body = json!({ "guid": guid, "indexerId": indexer_id });
        self.send(self.req(reqwest::Method::POST, "release").json(&body).timeout(RELEASE_TIMEOUT)).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_urls() {
        assert_eq!(normalize_url("192.168.1.2:7878/").unwrap(), "http://192.168.1.2:7878");
        assert_eq!(normalize_url("https://x.example/radarr").unwrap(), "https://x.example/radarr");
        assert!(normalize_url("ftp://x").is_err());
    }

    #[test]
    fn parses_releases_with_either_rejection_format() {
        let v: Value = serde_json::from_str(
            r#"{"guid":"g","indexerId":3,"title":"Movie.2021.2160p","indexer":"X","protocol":"torrent",
                "quality":{"quality":{"name":"Bluray-2160p"}},"size":1000,"ageHours":5.5,"seeders":10,
                "customFormatScore":100,"languages":[{"id":1,"name":"English"}],"rejected":true,
                "rejections":["Not wanted",{"reason":"Too big","type":"permanent"}]}"#,
        )
        .unwrap();
        let r = parse_release(&v).unwrap();
        assert_eq!((r.quality.as_str(), r.seeders, r.custom_format_score), ("Bluray-2160p", Some(10), 100));
        assert_eq!(r.rejections, vec!["Not wanted", "Too big"]);
        assert_eq!(r.languages, vec!["English"]);
    }

    #[test]
    fn picks_disks_of_root_folders() {
        let d = |p: &str| Disk { path: p.into(), label: String::new(), free: 1, total: 2 };
        let disks = vec![d("/"), d("/mnt/media"), d("/boot")];
        let out = library_disks(disks, &["/mnt/media/movies".into(), "/srv/tv".into()]);
        let paths: Vec<_> = out.iter().map(|x| x.path.as_str()).collect();
        assert_eq!(paths, vec!["/mnt/media", "/"]);
    }

    #[test]
    fn download_progress() {
        let v: Value = serde_json::from_str(r#"{"title":"t","size":200,"sizeleft":50,"trackedDownloadState":"downloading","timeleft":"00:10:00"}"#).unwrap();
        let d = parse_download(&v).unwrap();
        assert_eq!((d.progress, d.status.as_str()), (0.75, "downloading"));
    }
}
