//! Tauri commands: the only API the front end can reach.

use serde::Serialize;
use tauri::State;

use crate::config::SessionInfo;
use crate::error::{AppError, Result};
use crate::jellyfin::{JellyfinClient, models::*, normalize_server_url};
use crate::player::{PlayRequest, Player, PlayerInfo};
use crate::state::AppState;
use crate::{playback, platform, secrets};

const TICKS_PER_SECOND: f64 = 10_000_000.0;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    version: &'static str,
    flatpak: bool,
    /// Couch/TV mode: fullscreen, larger UI, controller-first (`--tv` or `JELLYRUST_TV=1`).
    tv: bool,
    player: PlayerInfo,
}

pub fn tv_mode_requested() -> bool {
    std::env::args().any(|a| a == "--tv") || std::env::var("JELLYRUST_TV").is_ok_and(|v| v == "1")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Home {
    resume: Vec<BaseItem>,
    next_up: Vec<BaseItem>,
    latest: Vec<BaseItem>,
}

#[tauri::command]
pub async fn app_info(state: State<'_, AppState>) -> Result<AppInfo> {
    Ok(AppInfo { version: env!("CARGO_PKG_VERSION"), flatpak: platform::is_flatpak(), tv: tv_mode_requested(), player: state.player.info().await })
}

#[tauri::command]
pub async fn last_server_url(state: State<'_, AppState>) -> Result<Option<String>> {
    Ok(state.config.lock().await.last_server_url.clone())
}

#[tauri::command]
pub async fn server_info(state: State<'_, AppState>, server_url: String) -> Result<PublicSystemInfo> {
    let device_id = state.config.lock().await.device_id.clone();
    JellyfinClient::new(state.http.clone(), &server_url, &device_id)?.public_info().await
}

#[tauri::command]
pub async fn login(
    state: State<'_, AppState>,
    server_url: String,
    username: String,
    password: String,
) -> Result<SessionInfo> {
    let server_url = normalize_server_url(&server_url)?;
    let device_id = state.config.lock().await.device_id.clone();
    let mut client = JellyfinClient::new(state.http.clone(), &server_url, &device_id)?;
    let info = client.public_info().await?;
    let auth = client.authenticate(&username, &password).await?;
    secrets::set_token(&server_url, &auth.user.id, &auth.access_token).await?;

    let session = SessionInfo {
        server_url: server_url.clone(),
        server_name: info.server_name,
        user_id: auth.user.id,
        user_name: auth.user.name,
    };
    {
        let mut cfg = state.config.lock().await;
        cfg.session = Some(session.clone());
        cfg.last_server_url = Some(server_url);
        cfg.save(&state.config_dir)?;
    }
    *state.client.write().await = Some(client);
    Ok(session)
}

/// Restore the saved session if its token is still in the keyring.
#[tauri::command]
pub async fn restore_session(state: State<'_, AppState>) -> Result<Option<SessionInfo>> {
    let (session, device_id) = {
        let cfg = state.config.lock().await;
        (cfg.session.clone(), cfg.device_id.clone())
    };
    let Some(session) = session else { return Ok(None) };
    let Some(token) = secrets::get_token(&session.server_url, &session.user_id).await? else {
        return Ok(None);
    };
    let client = JellyfinClient::new(state.http.clone(), &session.server_url, &device_id)?
        .with_session(&session.user_id, &token);
    *state.client.write().await = Some(client);
    Ok(Some(session))
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> Result<()> {
    let _ = state.player.stop().await;
    if let Some(client) = state.client.write().await.take() {
        let _ = client.logout().await; // best effort: server may be unreachable
    }
    let mut cfg = state.config.lock().await;
    if let Some(s) = cfg.session.take() {
        secrets::delete_token(&s.server_url, &s.user_id).await?;
    }
    cfg.save(&state.config_dir)
}

#[tauri::command]
pub async fn get_views(state: State<'_, AppState>) -> Result<Vec<BaseItem>> {
    state.client().await?.views().await
}

#[tauri::command]
pub async fn get_library_items(
    state: State<'_, AppState>,
    parent_id: String,
    start_index: u32,
    limit: u32,
) -> Result<ItemsPage> {
    state.client().await?.library_items(&parent_id, start_index, limit.min(500)).await
}

#[tauri::command]
pub async fn get_home(state: State<'_, AppState>) -> Result<Home> {
    let c = state.client().await?;
    let (resume, next_up, latest) = tokio::join!(c.resume(16), c.next_up(24), c.latest(None, 24));
    let hidden = state.config.lock().await.hidden_next_up.clone();
    let next_up = next_up?.into_iter().filter(|i| !hidden.contains(&i.id)).take(16).collect();
    Ok(Home { resume: resume?, next_up, latest: latest? })
}

#[tauri::command]
pub async fn get_item(state: State<'_, AppState>, item_id: String) -> Result<BaseItem> {
    state.client().await?.item(&item_id).await
}

#[tauri::command]
pub async fn get_seasons(state: State<'_, AppState>, series_id: String) -> Result<Vec<BaseItem>> {
    state.client().await?.seasons(&series_id).await
}

#[tauri::command]
pub async fn get_episodes(state: State<'_, AppState>, series_id: String, season_id: String) -> Result<Vec<BaseItem>> {
    state.client().await?.episodes(&series_id, &season_id).await
}

#[tauri::command]
pub async fn get_series_next_up(state: State<'_, AppState>, series_id: String) -> Result<Option<BaseItem>> {
    state.client().await?.series_next_up(&series_id).await
}

#[tauri::command]
pub async fn get_similar(state: State<'_, AppState>, item_id: String) -> Result<Vec<BaseItem>> {
    state.client().await?.similar(&item_id, 16).await
}

#[tauri::command]
pub async fn search(state: State<'_, AppState>, term: String) -> Result<Vec<BaseItem>> {
    let term = term.trim();
    if term.is_empty() {
        return Ok(Vec::new());
    }
    state.client().await?.search(term, 60).await
}

#[tauri::command]
pub async fn mark_played(state: State<'_, AppState>, item_id: String, played: bool) -> Result<()> {
    state.client().await?.set_played(&item_id, played).await
}

#[tauri::command]
pub async fn reset_progress(state: State<'_, AppState>, item_id: String) -> Result<()> {
    state.client().await?.reset_progress(&item_id).await
}

const MAX_HIDDEN_NEXT_UP: usize = 200;

#[tauri::command]
pub async fn hide_from_next_up(state: State<'_, AppState>, item_id: String) -> Result<()> {
    let mut cfg = state.config.lock().await;
    if !cfg.hidden_next_up.contains(&item_id) {
        cfg.hidden_next_up.push(item_id);
        let excess = cfg.hidden_next_up.len().saturating_sub(MAX_HIDDEN_NEXT_UP);
        cfg.hidden_next_up.drain(..excess);
    }
    cfg.save(&state.config_dir)
}

#[tauri::command]
pub async fn set_fullscreen(window: tauri::WebviewWindow, fullscreen: bool) -> Result<()> {
    window.set_fullscreen(fullscreen).map_err(|e| AppError::Other(e.to_string()))
}

/// Play a movie/episode; for a series, its next-up episode (or the first one).
#[tauri::command]
pub async fn play_item(app: tauri::AppHandle, state: State<'_, AppState>, item_id: String) -> Result<()> {
    let client = state.client().await?;
    let mut item = client.item(&item_id).await?;
    if item.item_type == "Series" {
        let next = match client.series_next_up(&item.id).await? {
            Some(ep) => Some(ep),
            None => {
                let seasons = client.seasons(&item.id).await?;
                match seasons.first() {
                    Some(season) => client.episodes(&item.id, &season.id).await?.into_iter().next(),
                    None => None,
                }
            }
        };
        let ep = next.ok_or_else(|| AppError::Other(format!("“{}” has no episodes", item.name)))?;
        item = client.item(&ep.id).await?;
    }
    if item.media_type.as_deref() != Some("Video") {
        return Err(AppError::Other(format!("“{}” is not directly playable yet", item.name)));
    }
    let title = match (&item.series_name, item.parent_index_number, item.index_number) {
        (Some(series), Some(s), Some(e)) => format!("{series} – S{s:02}E{e:02} – {}", item.name),
        _ => item.name.clone(),
    };
    // Resume point stored by Jellyfin (ours, reported by playback.rs, or another client's).
    let start_seconds = item
        .user_data
        .as_ref()
        .map(|u| u.playback_position_ticks as f64 / TICKS_PER_SECOND)
        .filter(|s| *s > 5.0);
    let media_source_id = item.media_sources.first().map(|m| m.id.clone()).unwrap_or_else(|| item.id.clone());

    let events = state.player.subscribe();
    state
        .player
        .play(PlayRequest {
            url: client.stream_url(&item.id, &media_source_id)?.to_string(),
            http_headers: vec![format!("Authorization: {}", client.auth_header())],
            title,
            start_seconds,
        })
        .await?;
    tokio::spawn(playback::report(app, client, events, item.id, media_source_id, start_seconds.unwrap_or(0.0)));
    Ok(())
}

#[tauri::command]
pub async fn stop_playback(state: State<'_, AppState>) -> Result<()> {
    state.player.stop().await
}
