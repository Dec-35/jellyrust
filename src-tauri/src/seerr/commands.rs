//! What the UI can do with Seerr, and what this user may do at all.

use std::collections::HashMap;

use serde::Serialize;
use tauri::State;

use super::api::{Options, Server};
use super::parse::Entry;
use super::{Unavailable, connect, default_url, normalize_url, reset};
use crate::downloads::RequestArg;
use crate::error::{AppError, Result};
use crate::state::AppState;
use crate::tmdb::{RequestInfo, Season};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeerrAccess {
    /// ready, password, off, none, unreachable
    state: &'static str,
    message: Option<String>,
    url: Option<String>,
    default_url: Option<String>,
    /// What Settings holds: null = default, empty = off.
    custom_url: Option<String>,
    request_movies: bool,
    request_shows: bool,
    choose_options: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Access {
    /// Jellyfin administrator: may use Radarr, Sonarr and Bazarr.
    admin: bool,
    seerr: SeerrAccess,
}

/// What to show and offer. Signs in to Seerr if that hasn't happened yet.
#[tauri::command]
pub async fn get_access(state: State<'_, AppState>) -> Result<Access> {
    let mut connected = connect(&state, None).await;
    // A session that ended and can't be renewed: start over, which says why.
    if let Ok(s) = &connected
        && s.verify().await.is_err()
    {
        reset(&state).await;
        connected = connect(&state, None).await;
    }
    let (custom, server) = {
        let cfg = state.config.lock().await;
        (cfg.requests_url.clone(), cfg.session.as_ref().map(|s| s.server_url.clone()))
    };
    let mut seerr = SeerrAccess {
        state: "ready",
        message: None,
        url: None,
        default_url: server.as_deref().and_then(default_url),
        custom_url: custom,
        request_movies: false,
        request_shows: false,
        choose_options: false,
    };
    match connected {
        Ok(s) => {
            let user = s.user().await;
            seerr.url = Some(s.base.clone());
            seerr.request_movies = user.can_request("movie");
            seerr.request_shows = user.can_request("tv");
            seerr.choose_options = user.can_choose_options();
        }
        Err(why) => {
            seerr.message = Some(why.message());
            seerr.state = match why {
                Unavailable::Off => "off",
                Unavailable::NoUrl => "none",
                Unavailable::Password(_) => "password",
                Unavailable::Unreachable(_) => "unreachable",
            };
        }
    }
    Ok(Access { admin: state.is_admin(), seerr })
}

/// `None`: back to the default address. Empty: no requests.
#[tauri::command]
pub async fn set_requests_url(state: State<'_, AppState>, url: Option<String>) -> Result<()> {
    let url = match url.as_deref().map(str::trim) {
        Some("") => Some(String::new()),
        Some(u) => Some(normalize_url(u)?),
        None => None,
    };
    {
        let mut cfg = state.config.lock().await;
        cfg.requests_url = url;
        cfg.save(&state.config_dir)?;
    }
    reset(&state).await;
    Ok(())
}

/// The fallback when Quick Connect doesn't work: the password, used once.
#[tauri::command]
pub async fn seerr_sign_in(state: State<'_, AppState>, password: String) -> Result<()> {
    reset(&state).await;
    match connect(&state, Some(&password)).await {
        Ok(_) => Ok(()),
        // Say what was wrong, not to sign in.
        Err(Unavailable::Password(e)) => Err(AppError::Other(e)),
        Err(why) => Err(why.into()),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleRequest {
    request: RequestInfo,
    seasons: Vec<Season>,
}

async fn title_state(state: &AppState, media_type: &str, tmdb_id: u64) -> Result<TitleRequest> {
    let d = connect(state, None).await?.details(media_type, tmdb_id).await?;
    Ok(TitleRequest { request: d.request, seasons: d.seasons })
}

/// Where a title's request stands (and each season's).
#[tauri::command]
pub async fn request_state(state: State<'_, AppState>, media_type: String, tmdb_id: u64) -> Result<TitleRequest> {
    title_state(&state, &media_type, tmdb_id).await
}

#[tauri::command]
pub async fn request_servers(state: State<'_, AppState>, media_type: String) -> Result<Vec<Server>> {
    connect(&state, None).await?.servers(&media_type).await
}

#[tauri::command]
pub async fn request_media(
    state: State<'_, AppState>,
    media_type: String,
    tmdb_id: u64,
    seasons: Option<Vec<i64>>,
    options: Option<Options>,
) -> Result<TitleRequest> {
    let seerr = connect(&state, None).await?;
    let title = seerr.details(&media_type, tmdb_id).await?;
    // Before asking: a show already here can't be told apart from the new
    // seasons by looking at the library.
    let owned = match state.client().await?.owned_tmdb_ids().await {
        Ok(ids) => ids.contains_key(&crate::history::key(&media_type, tmdb_id)),
        Err(_) => false,
    };
    let (id, waiting) = seerr.request(&media_type, tmdb_id, seasons.as_deref(), options.as_ref()).await?;
    // For the "it's ready" notification, and Downloads once approved.
    let arg = RequestArg {
        tmdb_id,
        arr_id: if media_type == "tv" { title.tvdb_id.unwrap_or(0) } else { i64::try_from(tmdb_id).unwrap_or(0) },
        title: title.title,
        poster: title.poster,
        year: title.year,
    };
    crate::downloads::record_request(&state, &media_type, arg, id, waiting, owned).await;
    title_state(&state, &media_type, tmdb_id).await
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MyRequest {
    #[serde(flatten)]
    entry: Entry,
    title: String,
    poster: Option<String>,
    year: Option<i32>,
    /// Jellyfin item, when the library has the title.
    item_id: Option<String>,
}

/// The user's own requests, with titles (the list only carries ids).
#[tauri::command]
pub async fn my_requests(state: State<'_, AppState>) -> Result<Vec<MyRequest>> {
    let seerr = connect(&state, None).await?;
    let (entries, _) = seerr.my_requests().await?;
    let owned = match state.client().await {
        Ok(c) => c.owned_tmdb_ids().await.unwrap_or_default(),
        Err(_) => HashMap::new(),
    };
    let mut tasks = tokio::task::JoinSet::new();
    for e in &entries {
        let key = crate::history::key(&e.media_type, e.tmdb_id);
        if state.titles.lock().await.contains_key(&key) {
            continue;
        }
        let (seerr, media_type, id) = (seerr.clone(), e.media_type.clone(), e.tmdb_id);
        tasks.spawn(async move { (key, seerr.details(&media_type, id).await) });
    }
    while let Some(done) = tasks.join_next().await {
        if let Ok((key, Ok(d))) = done {
            state.titles.lock().await.insert(key, (d.title, d.poster, d.year));
        }
    }
    let titles = state.titles.lock().await;
    Ok(entries
        .into_iter()
        .map(|entry| {
            let key = crate::history::key(&entry.media_type, entry.tmdb_id);
            let (title, poster, year) =
                titles.get(&key).cloned().unwrap_or_else(|| (format!("TMDB {}", entry.tmdb_id), None, None));
            MyRequest { item_id: owned.get(&key).cloned(), entry, title, poster, year }
        })
        .collect())
}

#[tauri::command]
pub async fn cancel_request(state: State<'_, AppState>, id: i64) -> Result<()> {
    connect(&state, None).await?.cancel(id).await?;
    crate::downloads::forget_seerr_request(&state, id).await;
    Ok(())
}
