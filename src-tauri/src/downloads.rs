//! The Downloads page (administrators): Radarr and Sonarr's queues together,
//! plus the titles asked for from this app (searching / downloading /
//! arrived). A watcher notices, for every user, when a request lands in
//! Jellyfin or is declined, and notifies them.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, State};

use crate::arr::{QueueItem, Service};
use crate::error::Result;
use crate::history;
use crate::requests::{Request, Requests};
use crate::state::AppState;

/// How often the watcher checks the library for requested titles.
const WATCH_EVERY: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestArg {
    pub tmdb_id: u64,
    /// TMDB id for movies, TVDB id for shows.
    pub arr_id: i64,
    pub title: String,
    pub poster: Option<String>,
    pub year: Option<i32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestView {
    #[serde(flatten)]
    pub request: Request,
    /// searching, downloading, arrived
    pub state: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Downloads {
    pub queue: Vec<QueueItem>,
    pub requests: Vec<RequestView>,
    /// Per-service failures ("Sonarr: …"); the rest still shows.
    pub errors: Vec<String>,
    /// At least one of Radarr/Sonarr is set up.
    pub configured: bool,
}

async fn user_id(state: &AppState) -> Option<String> {
    state.config.lock().await.session.as_ref().map(|s| s.user_id.clone())
}

/// Change the signed-in user's records, and save them.
async fn edit(state: &AppState, change: impl FnOnce(&mut Requests)) {
    let Some(user) = user_id(state).await else { return };
    let _lock = state.requests_lock.lock().await;
    let mut reqs = Requests::load(&state.config_dir, &user);
    change(&mut reqs);
    if let Err(e) = reqs.save(&state.config_dir, &user) {
        eprintln!("[requests] {e}");
    }
}

fn new_record(media_type: &str, arg: RequestArg) -> Request {
    Request {
        media_type: media_type.to_owned(),
        tmdb_id: arg.tmdb_id,
        arr_id: arg.arr_id,
        title: arg.title,
        poster: arg.poster,
        year: arg.year,
        requested_at: history::now(),
        arrived_at: None,
        item_id: None,
        request_id: None,
        awaiting_approval: false,
        was_owned: false,
    }
}

/// Remember a release grabbed in an interactive search.
pub async fn record(state: &AppState, media_type: &str, arg: RequestArg) {
    let r = new_record(media_type, arg);
    edit(state, |reqs| reqs.add(r)).await;
}

/// Remember a request made in Seerr.
pub async fn record_request(
    state: &AppState,
    media_type: &str,
    arg: RequestArg,
    request_id: i64,
    awaiting_approval: bool,
    was_owned: bool,
) {
    let r = Request { request_id: Some(request_id), awaiting_approval, was_owned, ..new_record(media_type, arg) };
    edit(state, |reqs| reqs.add(r)).await;
}

/// A Seerr request was withdrawn.
pub async fn forget_seerr_request(state: &AppState, request_id: i64) {
    edit(state, |reqs| {
        reqs.remove_request(request_id);
    })
    .await;
}

/// Fill in missing posters from requests or TMDB (cached for the session).
async fn fill_posters(state: &AppState, queue: &mut [QueueItem], requests: &[Request]) {
    let seerr = crate::seerr::connect(state, None).await.ok();
    for item in queue.iter_mut().filter(|i| i.poster.is_none()) {
        let Some(id) = item.tmdb_id else { continue };
        let key = history::key(&item.media_type, id);
        if let Some(r) = requests.iter().find(|r| r.key() == key && r.poster.is_some()) {
            item.poster = r.poster.clone();
            continue;
        }
        if let Some(p) = state.posters.lock().await.get(&key) {
            item.poster = p.clone();
            continue;
        }
        let Some(seerr) = &seerr else { continue };
        let poster = seerr.details(&item.media_type, id).await.ok().and_then(|d| d.poster);
        state.posters.lock().await.insert(key, poster.clone());
        item.poster = poster;
    }
}

async fn measure_speeds(state: &AppState, queue: &mut [QueueItem]) {
    let mut meter = state.speeds.lock().await;
    let now = std::time::Instant::now();
    let mut active = Vec::new();
    for item in queue.iter_mut().filter(|i| i.state == "downloading") {
        let key = format!("{}:{}:{}", item.service.name(), item.ids[0], item.release);
        item.speed = meter.update(&key, item.size * (1.0 - item.progress), now);
        active.push(key);
    }
    meter.retain(&active);
}

/// `live`: someone is watching progress, so have Radarr/Sonarr re-read their
/// download client (the result shows up on the next call).
#[tauri::command]
pub async fn get_downloads(state: State<'_, AppState>, live: Option<bool>) -> Result<Downloads> {
    let (mut queue, mut errors, mut configured) = (Vec::new(), Vec::new(), false);
    if !state.is_admin() {
        return Ok(Downloads { queue, requests: vec![], errors, configured });
    }
    for service in [Service::Radarr, Service::Sonarr] {
        let Ok(client) = crate::discover::arr_client(&state, service).await else { continue };
        configured = true;
        if live == Some(true) {
            if let Err(e) = client.refresh_queue().await {
                eprintln!("[downloads] refresh: {e}");
            }
        }
        match client.queue().await {
            Ok(q) => queue.extend(q),
            Err(e) => errors.push(e.to_string()),
        }
    }
    let requests = match user_id(&state).await {
        Some(user) => {
            let _lock = state.requests_lock.lock().await;
            let mut reqs = Requests::load(&state.config_dir, &user);
            let v = reqs.visible(history::now());
            let _ = reqs.save(&state.config_dir, &user);
            v
        }
        None => vec![],
    };
    fill_posters(&state, &mut queue, &requests).await;
    measure_speeds(&state, &mut queue).await;
    let downloading = |r: &Request| {
        queue.iter().any(|q| q.media_type == r.media_type && q.tmdb_id == Some(r.tmdb_id))
    };
    let requests = requests
        .into_iter()
        // Nothing to search for before approval, or without an id there.
        .filter(|r| r.arrived_at.is_some() || (!r.awaiting_approval && r.arr_id != 0))
        .map(|r| {
            let state = if r.arrived_at.is_some() {
                "arrived"
            } else if downloading(&r) {
                "downloading"
            } else {
                "searching"
            };
            RequestView { state: state.into(), request: r }
        })
        .collect();
    Ok(Downloads { queue, requests, errors, configured })
}

#[tauri::command]
pub async fn remove_download(state: State<'_, AppState>, service: Service, ids: Vec<i64>, blocklist: bool) -> Result<()> {
    crate::discover::arr_client(&state, service).await?.remove(&ids, blocklist).await
}

/// Search again for a request that hasn't found anything yet.
#[tauri::command]
pub async fn search_request(state: State<'_, AppState>, media_type: String, arr_id: i64) -> Result<()> {
    crate::discover::arr_client(&state, Service::for_media(&media_type)?).await?.search(arr_id).await
}

/// Drop a request from the list (Radarr/Sonarr keep the title).
#[tauri::command]
pub async fn forget_request(state: State<'_, AppState>, media_type: String, tmdb_id: u64) -> Result<()> {
    let Some(user) = user_id(&state).await else { return Ok(()) };
    let _lock = state.requests_lock.lock().await;
    let mut reqs = Requests::load(&state.config_dir, &user);
    if reqs.remove(&history::key(&media_type, tmdb_id)) {
        reqs.save(&state.config_dir, &user)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Arrived {
    title: String,
    item_id: Option<String>,
}

/// One pass: mark requests found in the library, notify about them.
async fn check_arrivals<R: tauri::Runtime>(app: &tauri::AppHandle<R>, state: &AppState) -> Result<()> {
    let Some(user) = user_id(state).await else { return Ok(()) };
    let before = Requests::load(&state.config_dir, &user);
    if before.pending().next().is_none() {
        return Ok(());
    }
    // Only needed (and only asked) while a Seerr request is open.
    let mut seerr = None;
    if before.pending().any(|r| r.request_id.is_some())
        && let Ok(s) = crate::seerr::connect(state, None).await
    {
        match s.my_requests().await {
            Ok((list, complete)) => {
                let states: std::collections::HashMap<i64, String> = list.into_iter().map(|e| (e.id, e.state)).collect();
                seerr = Some((states, complete));
            }
            Err(e) => eprintln!("[requests] {e}"),
        }
    }
    let client = state.client().await?;
    let owned = client.owned_tmdb_ids().await?;
    let changes = {
        let _lock = state.requests_lock.lock().await;
        let mut reqs = Requests::load(&state.config_dir, &user);
        let changes = reqs.update(&owned, seerr.as_ref().map(|(s, complete)| (s, *complete)), history::now());
        if changes.dirty {
            reqs.save(&state.config_dir, &user)?;
        }
        changes
    };
    for r in &changes.declined {
        notify(app, &r.title, format!("Your request for {} was declined.", r.title));
    }
    if changes.arrived.is_empty() {
        return Ok(());
    }
    // The library changed: refresh the "owned" cache too.
    *state.owned_tmdb.lock().await = Some((user, std::time::Instant::now(), owned));
    for r in changes.arrived {
        let what = if r.media_type == "tv" { "is in your library" } else { "is ready to watch" };
        notify(app, &r.title, format!("{} {what}.", r.title));
        let _ = app.emit("request-arrived", Arrived { title: r.title.clone(), item_id: r.item_id.clone() });
    }
    Ok(())
}

fn notify<R: tauri::Runtime>(app: &tauri::AppHandle<R>, title: &str, body: String) {
    use tauri_plugin_notification::NotificationExt;
    let res = app.notification().builder().title(title).body(body).show();
    if let Err(e) = res {
        eprintln!("[requests] notification: {e}");
    }
}

/// Watch for requested titles arriving while the app runs.
pub fn spawn_arrival_watch<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    use tauri::Manager;
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            let state = app.state::<AppState>();
            if state.client.read().await.is_some() {
                if let Err(e) = check_arrivals(&app, &state).await {
                    eprintln!("[requests] {e}");
                }
            }
            tokio::time::sleep(WATCH_EVERY).await;
        }
    });
}
