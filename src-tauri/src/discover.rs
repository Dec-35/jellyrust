//! Discovery: TMDB search/details/recommendations for titles the library
//! doesn't have, and handing them to Radarr (movies) / Sonarr (shows).
//! All keys stay here (keyring); the UI only sees results.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::State;

use crate::arr::{ArrClient, ArrConfig, ArrOptions, ArrState, Disk, Release, Service};
use crate::error::{AppError, Result};
use crate::history::{self, History};
use crate::jellyfin::JellyfinClient;
use crate::secrets;
use crate::state::AppState;
use crate::tmdb::{self, TmdbClient, TmdbDetails, TmdbItem};

const TMDB_ACCOUNT: &str = "tmdb:api-key";
const OWNED_TTL: Duration = Duration::from_secs(300);
const RECS_TTL: Duration = Duration::from_secs(6 * 3600);

/// API key for `account`, read from the keyring once per run.
pub async fn api_key(state: &AppState, account: &str) -> Option<String> {
    let mut keys = state.api_keys.lock().await;
    if let Some(k) = keys.get(account) {
        return k.clone();
    }
    let key = secrets::get_api_key(account).await.unwrap_or_else(|e| {
        eprintln!("[keyring] {account}: {e}");
        None
    });
    keys.insert(account.to_owned(), key.clone());
    key
}

pub async fn store_key(state: &AppState, account: &str, key: Option<&str>) -> Result<()> {
    secrets::set_api_key(account, key).await?;
    state.api_keys.lock().await.insert(account.to_owned(), key.map(str::to_owned));
    Ok(())
}

pub async fn tmdb_client(state: &AppState) -> Option<TmdbClient> {
    api_key(state, TMDB_ACCOUNT).await.map(|k| TmdbClient::new(state.http.clone(), k))
}

pub async fn arr_key(state: &AppState, service: Service) -> Option<String> {
    api_key(state, service.key_account()).await
}

async fn tmdb_or_err(state: &AppState) -> Result<TmdbClient> {
    tmdb_client(state).await.ok_or_else(|| AppError::Other("Add a TMDB API key in Settings first".into()))
}

/// Library titles by TMDB key (`movie:<id>`) → Jellyfin id, cached briefly.
async fn owned(state: &AppState, client: &JellyfinClient) -> Result<HashMap<String, String>> {
    let user = state.config.lock().await.session.as_ref().map(|s| s.user_id.clone()).unwrap_or_default();
    let mut cache = state.owned_tmdb.lock().await;
    if let Some((u, at, ids)) = cache.as_ref() {
        if *u == user && at.elapsed() < OWNED_TTL {
            return Ok(ids.clone());
        }
    }
    let ids = client.owned_tmdb_ids().await?;
    *cache = Some((user, Instant::now(), ids.clone()));
    Ok(ids)
}

fn owned_key(media_type: &str, id: u64) -> String {
    format!("{media_type}:{id}")
}

// ---------- TMDB ----------

/// TMDB movies and shows matching `term` that the library doesn't have
/// (empty without a TMDB key).
#[tauri::command]
pub async fn search_missing(state: State<'_, AppState>, term: String) -> Result<Vec<TmdbItem>> {
    let term = term.trim();
    let Some(tmdb) = tmdb_client(&state).await else { return Ok(vec![]) };
    if term.is_empty() {
        return Ok(vec![]);
    }
    let client = state.client().await?;
    let (found, owned) = tokio::join!(tmdb.search(term), owned(&state, &client));
    let owned = owned?;
    Ok(found?.into_iter().filter(|i| !owned.contains_key(&owned_key(&i.media_type, i.tmdb_id))).take(20).collect())
}

/// Save (after checking it) or clear (empty) the TMDB key.
#[tauri::command]
pub async fn set_tmdb_key(state: State<'_, AppState>, key: String) -> Result<()> {
    let key = key.trim();
    if key.is_empty() {
        store_key(&state, TMDB_ACCOUNT, None).await?;
    } else {
        TmdbClient::new(state.http.clone(), key.to_owned()).verify().await?;
        store_key(&state, TMDB_ACCOUNT, Some(key)).await?;
    }
    *state.recommendations.lock().await = None;
    Ok(())
}

/// A TMDB title page. Its recommendations skip what the library has;
/// `libraryItemId` is set when the library has the title itself.
#[tauri::command]
pub async fn tmdb_details(state: State<'_, AppState>, media_type: String, tmdb_id: u64) -> Result<TmdbDetails> {
    let tmdb = tmdb_or_err(&state).await?;
    let client = state.client().await?;
    let (details, owned) = tokio::join!(tmdb.details(&media_type, tmdb_id), owned(&state, &client));
    let (mut details, owned) = (details?, owned?);
    details.library_item_id = owned.get(&owned_key(&media_type, tmdb_id)).cloned();
    details.recommendations.retain(|i| !owned.contains_key(&owned_key(&i.media_type, i.tmdb_id)));
    Ok(details)
}

/// TMDB recommendations for a library item (episodes use their series),
/// minus what the library has: they follow Jellyfin's own "More like this".
#[tauri::command]
pub async fn library_recommendations(state: State<'_, AppState>, item_id: String) -> Result<Vec<TmdbItem>> {
    let Some(tmdb) = tmdb_client(&state).await else { return Ok(vec![]) };
    let client = state.client().await?;
    let mut item = client.item(&item_id).await?;
    if item.item_type == "Episode" || item.item_type == "Season" {
        let Some(series) = item.series_id.clone() else { return Ok(vec![]) };
        item = client.item(&series).await?;
    }
    let kind = match item.item_type.as_str() {
        "Movie" => "movie",
        "Series" => "tv",
        _ => return Ok(vec![]),
    };
    let Some(id) = item.provider_ids.get("Tmdb").and_then(|t| t.parse().ok()) else { return Ok(vec![]) };
    let (recs, owned) = tokio::join!(tmdb.recommendations(kind, id), owned(&state, &client));
    let owned = owned?;
    let disliked = crate::taste::load(&state).await.disliked();
    Ok(recs?
        .into_iter()
        .filter(|i| {
            let k = owned_key(&i.media_type, i.tmdb_id);
            !owned.contains_key(&k) && !disliked.contains(&k)
        })
        .collect())
}

/// Background trailer for a TMDB page (same cache as library trailers).
#[tauri::command]
pub async fn prepare_tmdb_trailer(state: State<'_, AppState>, media_type: String, tmdb_id: u64) -> Result<Option<String>> {
    if !state.config.lock().await.trailers() {
        return Ok(None);
    }
    let details = tmdb_or_err(&state).await?.details(&media_type, tmdb_id).await?;
    let key = format!("tmdb-{media_type}-{tmdb_id}");
    Ok(state.trailers.get(&key, &details.trailers).await?.and_then(|p| state.trailers.url(&p)))
}

const TRENDING_TTL: Duration = Duration::from_secs(3600);

/// TMDB's trending titles for "day" or "week". Library titles stay in the
/// list but carry their Jellyfin id.
#[tauri::command]
pub async fn get_trending(state: State<'_, AppState>, window: String) -> Result<Vec<TmdbItem>> {
    let key = if window == "day" { "trending-day" } else { "trending-week" };
    let list = trending_inner(&state, window).await?;
    crate::snapshots::store(&state, key, &list).await;
    Ok(list)
}

async fn trending_inner(state: &AppState, window: String) -> Result<Vec<TmdbItem>> {
    let Some(tmdb) = tmdb_client(&state).await else { return Ok(vec![]) };
    let cached = state.trending.lock().await.get(&window).filter(|(at, _)| at.elapsed() < TRENDING_TTL).map(|(_, l)| l.clone());
    let list = match cached {
        Some(l) => l,
        None => {
            let l = tmdb.trending(&window).await?;
            state.trending.lock().await.insert(window, (Instant::now(), l.clone()));
            l
        }
    };
    let owned = owned(&state, &state.client().await?).await?;
    let disliked = crate::taste::load(state).await.disliked();
    Ok(list
        .into_iter()
        .filter(|i| !disliked.contains(&owned_key(&i.media_type, i.tmdb_id)))
        .map(|mut i| {
            i.library_item_id = owned.get(&owned_key(&i.media_type, i.tmdb_id)).cloned();
            i
        })
        .collect())
}

// ---------- Watch history + recommendations ----------

/// Most recent episodes scanned per sync (series are what matter).
const SYNC_EPISODES: u32 = 500;
/// Seeds: most recent titles + random older ones + favourites.
const RECENT_SEEDS: usize = 6;
const OLDER_SEEDS: usize = 3;
const FAVOURITE_SEEDS: usize = 2;
/// Liked titles always seed recommendations (most recent first).
const LIKED_SEEDS: usize = 3;

fn user_id_of(cfg: &crate::config::Config) -> Option<String> {
    cfg.session.as_ref().map(|s| s.user_id.clone())
}

/// Merge entries into the signed-in user's history; drops cached
/// recommendations when something new was watched.
async fn merge_history(state: &AppState, entries: Vec<history::Entry>) -> Result<usize> {
    let Some(user) = user_id_of(&*state.config.lock().await) else { return Ok(0) };
    let _guard = state.history_lock.lock().await;
    let dir = state.config_dir.clone();
    let (added, user) = tokio::task::spawn_blocking(move || -> Result<(usize, String)> {
        let mut h = History::load(&dir, &user);
        let added = h.merge(entries);
        h.save(&dir, &user)?;
        Ok((added, user))
    })
    .await
    .map_err(|e| AppError::Other(e.to_string()))??;
    if added > 0 {
        eprintln!("[history] {added} new title(s) for {user}");
        *state.recommendations.lock().await = None;
    }
    Ok(added)
}

async fn load_history(state: &AppState) -> History {
    let Some(user) = user_id_of(&*state.config.lock().await) else { return History::default() };
    let dir = state.config_dir.clone();
    tokio::task::spawn_blocking(move || History::load(&dir, &user)).await.unwrap_or_default()
}

/// Copy Jellyfin's watched titles into the history (catches other clients,
/// before their files get deleted).
pub async fn sync_history(state: &AppState) -> Result<usize> {
    let client = state.client().await?;
    let entries = client.played_titles(SYNC_EPISODES).await?;
    merge_history(state, entries).await
}

/// Record a title watched in this app right away.
pub async fn record_watched(state: &AppState, client: &JellyfinClient, item: &crate::jellyfin::models::BaseItem) {
    let found = match (item.item_type.as_str(), item.series_id.as_deref()) {
        ("Movie", _) => item.provider_ids.get("Tmdb").map(|t| ("movie", t.clone(), item.name.clone())),
        ("Episode", Some(series)) => match client.item(series).await {
            Ok(s) => s.provider_ids.get("Tmdb").map(|t| ("tv", t.clone(), s.name.clone())),
            Err(e) => {
                eprintln!("[history] series lookup: {e}");
                None
            }
        },
        ("Series", _) => item.provider_ids.get("Tmdb").map(|t| ("tv", t.clone(), item.name.clone())),
        _ => None,
    };
    let Some((kind, tmdb, title)) = found else { return };
    let Ok(tmdb_id) = tmdb.parse() else { return };
    let entry = history::Entry { media_type: kind.into(), tmdb_id, title, last_watched: history::now() };
    if let Err(e) = merge_history(state, vec![entry]).await {
        eprintln!("[history] {e}");
    }
}

/// Keep the history in sync while the app runs (startup, then periodically).
pub fn spawn_history_sync<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    use tauri::Manager;
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        loop {
            let state = app.state::<AppState>();
            if state.client.read().await.is_some() {
                if let Err(e) = sync_history(&state).await {
                    eprintln!("[history] sync: {e}");
                }
            }
            tokio::time::sleep(Duration::from_secs(30 * 60)).await;
        }
    });
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecRow {
    pub title: String,
    pub items: Vec<TmdbItem>,
}

/// Home rows: "Recommended for you" (TMDB recommendations of titles from the
/// app's watch history, deleted ones included, plus favourites, blended) and
/// a few "Because you watched". Leaves out what's in the library or was
/// already watched. Cached for a few hours, or until something new is watched.
#[tauri::command]
pub async fn get_recommendations(state: State<'_, AppState>, refresh: bool) -> Result<Vec<RecRow>> {
    let rows = recommendations_inner(&state, refresh).await?;
    crate::snapshots::store(&state, "recommendations", &rows).await;
    Ok(rows)
}

async fn recommendations_inner(state: &AppState, refresh: bool) -> Result<Vec<RecRow>> {
    let Some(tmdb) = tmdb_client(&state).await else { return Ok(vec![]) };
    if let Err(e) = sync_history(&state).await {
        eprintln!("[history] sync: {e}");
    }
    let user = user_id_of(&*state.config.lock().await).unwrap_or_default();
    if !refresh {
        if let Some((u, at, rows)) = state.recommendations.lock().await.as_ref() {
            if *u == user && at.elapsed() < RECS_TTL {
                return Ok(rows.clone());
            }
        }
    }
    let client = state.client().await?;
    let (favourites, owned) = tokio::join!(client.favourite_titles(), owned(&state, &client));
    let owned = owned?;
    let watched = load_history(&state).await;
    let taste = crate::taste::load(state).await;
    let disliked = taste.disliked();

    // Liked titles first, then watch history and favourites; never a title
    // the user isn't interested in.
    let liked: Vec<(String, String, u64)> =
        taste.liked().into_iter().take(LIKED_SEEDS).map(|e| (e.title, e.media_type, e.tmdb_id)).collect();
    let liked_keys: std::collections::HashSet<String> = liked.iter().map(|s| owned_key(&s.1, s.2)).collect();
    let mut seeds = liked;
    let mut add_seeds = |more: Vec<(String, String, u64)>, limit: usize| {
        let mut n = 0;
        for s in more {
            let k = owned_key(&s.1, s.2);
            if n < limit && !disliked.contains(&k) && !seeds.iter().any(|o| o.1 == s.1 && o.2 == s.2) {
                seeds.push(s);
                n += 1;
            }
        }
    };
    add_seeds(
        watched.seeds(RECENT_SEEDS, OLDER_SEEDS).into_iter().map(|e| (e.title, e.media_type, e.tmdb_id)).collect(),
        RECENT_SEEDS + OLDER_SEEDS,
    );
    let mut favs = favourites.unwrap_or_default();
    fastrand::shuffle(&mut favs);
    add_seeds(favs, FAVOURITE_SEEDS);

    let mut tasks = tokio::task::JoinSet::new();
    for (i, (_, kind, id)) in seeds.iter().cloned().enumerate() {
        let tmdb = tmdb.clone();
        tasks.spawn(async move { (i, tmdb.recommendations(&kind, id).await) });
    }
    let mut lists = vec![Vec::new(); seeds.len()];
    while let Some(res) = tasks.join_next().await {
        match res {
            Ok((i, Ok(list))) => lists[i] = list,
            Ok((i, Err(e))) => eprintln!("[recs] {}: {e}", seeds[i].0),
            Err(e) => eprintln!("[recs] task: {e}"),
        }
    }
    let seen = |i: &TmdbItem| {
        let k = owned_key(&i.media_type, i.tmdb_id);
        owned.contains_key(&k) || disliked.contains(&k) || watched.contains(&history::key(&i.media_type, i.tmdb_id))
    };
    let mut rows = vec![];
    let blended = tmdb::blend(&lists, &seen, 24);
    if !blended.is_empty() {
        rows.push(RecRow { title: "Recommended for you".into(), items: blended });
    }
    for (seed, list) in seeds.iter().zip(&lists) {
        let items: Vec<_> = list.iter().filter(|i| !seen(i)).take(16).cloned().collect();
        if items.len() >= 6 {
            let why = if liked_keys.contains(&owned_key(&seed.1, seed.2)) { "liked" } else { "watched" };
            rows.push(RecRow { title: format!("Because you {why} {}", seed.0), items });
        }
        if rows.len() >= 4 {
            break;
        }
    }
    *state.recommendations.lock().await = Some((user, Instant::now(), rows.clone()));
    Ok(rows)
}

// ---------- Radarr / Sonarr ----------

async fn arr(state: &AppState, service: Service) -> Result<(ArrClient, ArrConfig)> {
    let cfg = match service {
        Service::Radarr => state.config.lock().await.radarr.clone(),
        Service::Sonarr => state.config.lock().await.sonarr.clone(),
    };
    let key = arr_key(state, service).await;
    match key {
        Some(k) if !cfg.url.is_empty() => Ok((ArrClient::new(state.http.clone(), service, &cfg.url, &k)?, cfg)),
        _ => Err(AppError::Other(format!("Set up {} in Settings first", service.name()))),
    }
}

/// Client for a configured Radarr/Sonarr (error if not set up).
pub async fn arr_client(state: &AppState, service: Service) -> Result<ArrClient> {
    arr(state, service).await.map(|(c, _)| c)
}

async fn save_arr(state: &AppState, service: Service, f: impl FnOnce(&mut ArrConfig)) -> Result<()> {
    let mut cfg = state.config.lock().await;
    f(match service {
        Service::Radarr => &mut cfg.radarr,
        Service::Sonarr => &mut cfg.sonarr,
    });
    cfg.save(&state.config_dir)
}

/// Check URL + key, save them, and return the profiles/folders to pick
/// from. Keeps earlier picks that still exist, else picks the first ones.
#[tauri::command]
pub async fn arr_connect(state: State<'_, AppState>, service: Service, url: String, key: String) -> Result<ArrOptions> {
    let url = crate::arr::normalize_url(&url)?;
    let key = match key.trim() {
        "" => arr_key(&state, service).await.ok_or_else(|| AppError::Other("Enter the API key".into()))?,
        k => k.to_owned(),
    };
    let options = ArrClient::new(state.http.clone(), service, &url, &key)?.options().await?;
    store_key(&state, service.key_account(), Some(&key)).await?;
    let opts = options.clone();
    save_arr(&state, service, move |c| {
        c.url = url;
        if !c.quality_profile_id.is_some_and(|id| opts.quality_profiles.iter().any(|p| p.id == id)) {
            c.quality_profile_id = opts.quality_profiles.first().map(|p| p.id);
        }
        if !c.root_folder.as_ref().is_some_and(|f| opts.root_folders.iter().any(|r| &r.path == f)) {
            c.root_folder = opts.root_folders.first().map(|r| r.path.clone());
        }
    })
    .await?;
    Ok(options)
}

/// Disk usage of the library disks, from Radarr and Sonarr (whichever are
/// set up; the same disk is listed once).
#[tauri::command]
pub async fn disk_usage(state: State<'_, AppState>) -> Result<Vec<Disk>> {
    let mut disks: Vec<Disk> = vec![];
    for service in [Service::Radarr, Service::Sonarr] {
        let Ok((client, _)) = arr(&state, service).await else { continue };
        match client.disks().await {
            Ok(list) => {
                for d in list {
                    // Same disk from both services: same size and free space.
                    if !disks.iter().any(|o| o.path == d.path || (o.total == d.total && o.free.abs_diff(d.free) < 1 << 30)) {
                        disks.push(d);
                    }
                }
            }
            Err(e) => eprintln!("[disk] {}: {e}", service.name()),
        }
    }
    Ok(disks)
}

#[tauri::command]
pub async fn arr_options(state: State<'_, AppState>, service: Service) -> Result<ArrOptions> {
    arr(&state, service).await?.0.options().await
}

#[tauri::command]
pub async fn arr_set_defaults(
    state: State<'_, AppState>,
    service: Service,
    quality_profile_id: i64,
    root_folder: String,
) -> Result<()> {
    save_arr(&state, service, move |c| {
        c.quality_profile_id = Some(quality_profile_id);
        c.root_folder = Some(root_folder);
    })
    .await
}

#[tauri::command]
pub async fn arr_disconnect(state: State<'_, AppState>, service: Service) -> Result<()> {
    store_key(&state, service.key_account(), None).await?;
    save_arr(&state, service, |c| *c = ArrConfig::default()).await
}

/// `id`: TMDB id for movies, TVDB id for shows.
#[tauri::command]
pub async fn arr_state(state: State<'_, AppState>, media_type: String, id: i64) -> Result<ArrState> {
    arr(&state, Service::for_media(&media_type)?).await?.0.state(id).await
}

/// Add with the default profile/folder and start an automatic search.
#[tauri::command]
pub async fn arr_add(
    state: State<'_, AppState>,
    media_type: String,
    id: i64,
    request: Option<crate::downloads::RequestArg>,
) -> Result<ArrState> {
    let (client, cfg) = arr(&state, Service::for_media(&media_type)?).await?;
    client.add(id, &cfg, true).await?;
    if let Some(r) = request {
        crate::downloads::record(&state, &media_type, r).await;
    }
    client.state(id).await
}

/// Interactive search (adds the title first, without searching, if needed).
/// Shows search one season.
#[tauri::command]
pub async fn arr_releases(
    state: State<'_, AppState>,
    media_type: String,
    id: i64,
    season: Option<i64>,
) -> Result<Vec<Release>> {
    let (client, cfg) = arr(&state, Service::for_media(&media_type)?).await?;
    let arr_id = client.add(id, &cfg, false).await?;
    client.releases(arr_id, season).await
}

#[tauri::command]
pub async fn arr_grab(
    state: State<'_, AppState>,
    media_type: String,
    guid: String,
    indexer_id: i64,
    request: Option<crate::downloads::RequestArg>,
) -> Result<()> {
    arr(&state, Service::for_media(&media_type)?).await?.0.grab(&guid, indexer_id).await?;
    if let Some(r) = request {
        crate::downloads::record(&state, &media_type, r).await;
    }
    Ok(())
}
