//! Bazarr: subtitles for library titles. Bazarr knows titles by their
//! Radarr movie id / Sonarr episode id, so a Jellyfin item is mapped through
//! Radarr/Sonarr first (TMDB / TVDB ids). After a download, Jellyfin is
//! asked to rescan the item so the new track shows up.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::State;

use crate::arr::{ArrClient, Service};
use crate::error::{AppError, Result};
use crate::jellyfin::JellyfinClient;
use crate::jellyfin::models::BaseItem;
use crate::state::AppState;

pub const KEY_ACCOUNT: &str = "bazarr:api-key";
/// Provider searches can be slow.
const SEARCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

#[derive(Clone)]
pub struct BazarrClient {
    http: reqwest::Client,
    base: String,
    key: String,
}

/// What Bazarr's ids are for one Jellyfin item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    Movie { radarr_id: i64 },
    Episode { series_id: i64, episode_id: i64 },
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SubLang {
    pub name: String,
    /// ISO 639-1 code ("en").
    pub code: String,
    pub forced: bool,
    pub hi: bool,
    /// Present for existing subtitles.
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub current: Vec<SubLang>,
    pub missing: Vec<SubLang>,
}

/// One interactive-search result. `subtitle` is Bazarr's opaque handle.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub provider: String,
    pub subtitle: String,
    pub language: String,
    pub score: f64,
    pub hi: bool,
    pub forced: bool,
    pub original_format: bool,
    #[serde(default)]
    pub release: Vec<String>,
    #[serde(default)]
    pub uploader: Option<String>,
    #[serde(default)]
    pub matches: Vec<String>,
    #[serde(default)]
    pub mismatches: Vec<String>,
}

fn flag(v: &Value, k: &str) -> bool {
    match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "True" || s == "true",
        _ => false,
    }
}

fn strs(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

fn parse_lang(v: &Value) -> Option<SubLang> {
    Some(SubLang {
        name: v.get("name")?.as_str()?.to_owned(),
        code: v.get("code2").and_then(Value::as_str).unwrap_or_default().to_owned(),
        forced: flag(v, "forced"),
        hi: flag(v, "hi"),
        path: v.get("path").and_then(Value::as_str).map(str::to_owned),
    })
}

fn parse_overview(item: &Value) -> Overview {
    let list = |k: &str| item.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(parse_lang).collect()).unwrap_or_default();
    // Embedded tracks are listed without a path; only files Bazarr manages have one.
    Overview { current: list("subtitles"), missing: list("missing_subtitles") }
}

fn parse_found(v: &Value) -> Option<Found> {
    Some(Found {
        provider: v.get("provider")?.as_str()?.to_owned(),
        subtitle: v.get("subtitle")?.as_str()?.to_owned(),
        language: v.get("language").and_then(Value::as_str).unwrap_or_default().to_owned(),
        score: v.get("score").and_then(Value::as_f64).unwrap_or(0.0),
        hi: flag(v, "hearing_impaired"),
        forced: flag(v, "forced"),
        original_format: flag(v, "original_format"),
        release: strs(v.get("release_info")),
        uploader: v.get("uploader").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned),
        matches: strs(v.get("matches")),
        mismatches: strs(v.get("dont_matches")),
    })
}

fn bool_param(b: bool) -> &'static str {
    if b { "True" } else { "False" }
}

impl BazarrClient {
    pub fn new(http: reqwest::Client, base: &str, key: &str) -> Result<Self> {
        Ok(Self { http, base: crate::arr::normalize_url(base)?, key: key.trim().to_owned() })
    }

    fn req(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http.request(method, format!("{}/api/{path}", self.base)).header("X-API-KEY", &self.key)
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> Result<Value> {
        let res = req.send().await.map_err(|e| AppError::Other(format!("Bazarr: {e}")))?;
        let status = res.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(AppError::Other("Bazarr rejected the API key".into()));
        }
        let text = res.text().await.unwrap_or_default();
        if !status.is_success() {
            let msg = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_owned))
                .unwrap_or_else(|| status.to_string());
            return Err(AppError::Other(format!("Bazarr: {msg}")));
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// Check URL + key; returns Bazarr's version.
    pub async fn version(&self) -> Result<String> {
        let v = self.send(self.req(reqwest::Method::GET, "system/status")).await?;
        v.pointer("/data/bazarr_version")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| AppError::Other("that URL doesn't look like Bazarr".into()))
    }

    pub async fn overview(&self, target: Target) -> Result<Overview> {
        let path = match target {
            Target::Movie { radarr_id } => format!("movies?radarrid[]={radarr_id}"),
            Target::Episode { episode_id, .. } => format!("episodes?episodeid[]={episode_id}"),
        };
        let v = self.send(self.req(reqwest::Method::GET, &path)).await?;
        let item = v.pointer("/data/0").ok_or_else(|| AppError::Other("Bazarr doesn't know this title yet (it syncs with Radarr/Sonarr periodically)".into()))?;
        Ok(parse_overview(item))
    }

    /// Interactive search across Bazarr's providers (all profile languages).
    pub async fn search(&self, target: Target) -> Result<Vec<Found>> {
        let req = match target {
            Target::Movie { radarr_id } => self.req(reqwest::Method::GET, "providers/movies").query(&[("radarrid", radarr_id)]),
            Target::Episode { episode_id, .. } => {
                self.req(reqwest::Method::GET, "providers/episodes").query(&[("episodeid", episode_id)])
            }
        };
        let v = self.send(req.timeout(SEARCH_TIMEOUT)).await?;
        let mut found: Vec<Found> =
            v.get("data").and_then(Value::as_array).map(|a| a.iter().filter_map(parse_found).collect()).unwrap_or_default();
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        Ok(found)
    }

    /// Download one search result.
    pub async fn download(&self, target: Target, f: &Found) -> Result<()> {
        let common = [
            ("hi", bool_param(f.hi).to_owned()),
            ("forced", bool_param(f.forced).to_owned()),
            ("original_format", bool_param(f.original_format).to_owned()),
            ("provider", f.provider.clone()),
            ("subtitle", f.subtitle.clone()),
        ];
        let req = match target {
            Target::Movie { radarr_id } => {
                self.req(reqwest::Method::POST, "providers/movies").query(&[("radarrid", radarr_id.to_string())])
            }
            Target::Episode { series_id, episode_id } => self
                .req(reqwest::Method::POST, "providers/episodes")
                .query(&[("seriesid", series_id.to_string()), ("episodeid", episode_id.to_string())]),
        };
        self.send(req.query(&common).timeout(SEARCH_TIMEOUT)).await.map(|_| ())
    }

    /// Let Bazarr pick and download the best subtitle for one language.
    pub async fn auto(&self, target: Target, language: &str, hi: bool, forced: bool) -> Result<()> {
        let flags = [("language", language.to_owned()), ("hi", bool_param(hi).into()), ("forced", bool_param(forced).into())];
        let req = match target {
            Target::Movie { radarr_id } => {
                self.req(reqwest::Method::PATCH, "movies/subtitles").query(&[("radarrid", radarr_id.to_string())])
            }
            Target::Episode { series_id, episode_id } => self
                .req(reqwest::Method::PATCH, "episodes/subtitles")
                .query(&[("seriesid", series_id.to_string()), ("episodeid", episode_id.to_string())]),
        };
        self.send(req.query(&flags).timeout(SEARCH_TIMEOUT)).await.map(|_| ())
    }
}

// ---------- commands ----------

async fn client(state: &AppState) -> Result<BazarrClient> {
    let url = state.config.lock().await.bazarr_url.clone();
    let key = crate::discover::api_key(state, KEY_ACCOUNT).await;
    match (url, key) {
        (Some(u), Some(k)) if !u.is_empty() => BazarrClient::new(state.http.clone(), &u, &k),
        _ => Err(AppError::Other("Set up Bazarr in Settings first".into())),
    }
}

/// Map a Jellyfin movie/episode to Bazarr's ids through Radarr/Sonarr.
async fn target(state: &AppState, jf: &JellyfinClient, item: &BaseItem) -> Result<Target> {
    let not_managed = |s: &str| AppError::Other(format!("This title isn't in {s}, so Bazarr doesn't manage it"));
    match item.item_type.as_str() {
        "Movie" => {
            let tmdb: i64 = item.provider_ids.get("Tmdb").and_then(|t| t.parse().ok()).ok_or_else(|| not_managed("Radarr"))?;
            let radarr = arr(state, Service::Radarr).await?;
            let radarr_id = radarr.id_of(tmdb).await?.ok_or_else(|| not_managed("Radarr"))?;
            Ok(Target::Movie { radarr_id })
        }
        "Episode" => {
            let series = jf.item(item.series_id.as_deref().ok_or_else(|| not_managed("Sonarr"))?).await?;
            let tvdb: i64 = series.provider_ids.get("Tvdb").and_then(|t| t.parse().ok()).ok_or_else(|| not_managed("Sonarr"))?;
            let (Some(season), Some(episode)) = (item.parent_index_number, item.index_number) else {
                return Err(not_managed("Sonarr"));
            };
            let sonarr = arr(state, Service::Sonarr).await?;
            let series_id = sonarr.id_of(tvdb).await?.ok_or_else(|| not_managed("Sonarr"))?;
            let episode_id = sonarr
                .episode_id(series_id, i64::from(season), i64::from(episode))
                .await?
                .ok_or_else(|| not_managed("Sonarr"))?;
            Ok(Target::Episode { series_id, episode_id })
        }
        _ => Err(AppError::Other("Subtitles are found per movie or episode".into())),
    }
}

async fn arr(state: &AppState, service: Service) -> Result<ArrClient> {
    crate::discover::arr_client(state, service).await
}

async fn resolve(state: &AppState, item_id: &str) -> Result<(JellyfinClient, Target)> {
    let jf = state.client().await?;
    let item = jf.item(item_id).await?;
    let t = target(state, &jf, &item).await?;
    Ok((jf, t))
}

/// Rescan so Jellyfin lists the new subtitle (needs an admin account).
async fn refresh(jf: &JellyfinClient, item_id: &str) -> bool {
    match jf.refresh_item(item_id).await {
        Ok(()) => true,
        Err(e) => {
            eprintln!("[bazarr] Jellyfin refresh: {e}");
            false
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    /// Jellyfin rescanned the item; otherwise the track appears after the next library scan.
    refreshed: bool,
}

#[tauri::command]
pub async fn bazarr_connect(state: State<'_, AppState>, url: String, key: String) -> Result<String> {
    state.require_admin()?;
    let url = crate::arr::normalize_url(&url)?;
    let key = match key.trim() {
        "" => crate::discover::api_key(&state, KEY_ACCOUNT).await.ok_or_else(|| AppError::Other("Enter the API key".into()))?,
        k => k.to_owned(),
    };
    let version = BazarrClient::new(state.http.clone(), &url, &key)?.version().await?;
    crate::discover::store_key(&state, KEY_ACCOUNT, Some(&key)).await?;
    let mut cfg = state.config.lock().await;
    cfg.bazarr_url = Some(url);
    cfg.save(&state.config_dir)?;
    Ok(version)
}

#[tauri::command]
pub async fn bazarr_disconnect(state: State<'_, AppState>) -> Result<()> {
    state.require_admin()?;
    crate::discover::store_key(&state, KEY_ACCOUNT, None).await?;
    let mut cfg = state.config.lock().await;
    cfg.bazarr_url = None;
    cfg.save(&state.config_dir)
}

#[tauri::command]
pub async fn subtitles_overview(state: State<'_, AppState>, item_id: String) -> Result<Overview> {
    state.require_admin()?;
    let bz = client(&state).await?;
    let (_, t) = resolve(&state, &item_id).await?;
    bz.overview(t).await
}

#[tauri::command]
pub async fn subtitles_search(state: State<'_, AppState>, item_id: String) -> Result<Vec<Found>> {
    state.require_admin()?;
    let bz = client(&state).await?;
    let (_, t) = resolve(&state, &item_id).await?;
    bz.search(t).await
}

#[tauri::command]
pub async fn subtitles_download(state: State<'_, AppState>, item_id: String, found: Found) -> Result<Done> {
    state.require_admin()?;
    let bz = client(&state).await?;
    let (jf, t) = resolve(&state, &item_id).await?;
    bz.download(t, &found).await?;
    Ok(Done { refreshed: refresh(&jf, &item_id).await })
}

#[tauri::command]
pub async fn subtitles_auto(
    state: State<'_, AppState>,
    item_id: String,
    language: String,
    hi: bool,
    forced: bool,
) -> Result<Done> {
    state.require_admin()?;
    let bz = client(&state).await?;
    let (jf, t) = resolve(&state, &item_id).await?;
    bz.auto(t, &language, hi, forced).await?;
    Ok(Done { refreshed: refresh(&jf, &item_id).await })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_overview_and_results() {
        let item: Value = serde_json::from_str(
            r#"{"subtitles":[{"name":"English","code2":"en","forced":false,"hi":false,"path":"/m/a.en.srt"},
                             {"name":"French","code2":"fr","forced":"True","hi":"False","path":null}],
                "missing_subtitles":[{"name":"Spanish","code2":"es","forced":false,"hi":false}]}"#,
        )
        .unwrap();
        let o = parse_overview(&item);
        assert_eq!(o.current.len(), 2);
        assert!(o.current[1].forced && o.current[1].path.is_none());
        assert_eq!(o.missing[0].code, "es");

        let r: Value = serde_json::from_str(
            r#"{"provider":"opensubtitlescom","subtitle":"opaque","language":"en","score":95.5,
                "hearing_impaired":"True","forced":"False","original_format":"False",
                "release_info":["Movie.2021.1080p.WEB"],"matches":["title","year"],"dont_matches":["source"]}"#,
        )
        .unwrap();
        let f = parse_found(&r).unwrap();
        assert!(f.hi && !f.forced);
        assert_eq!((f.score, f.release.len(), f.mismatches.len()), (95.5, 1, 1));
    }
}
