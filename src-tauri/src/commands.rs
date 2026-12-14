//! Tauri commands: the only API the front end can reach.

use std::sync::atomic::Ordering;

use serde::Serialize;
use tauri::{Emitter, Manager, State};

use crate::config::SessionInfo;
use crate::error::{AppError, Result};
use crate::jellyfin::{JellyfinClient, models::*, normalize_server_url};
use crate::playback::PlayOptions;
use crate::player::{Player, PlayerInfo};
use crate::arr::{ArrConfig, Service};
use crate::state::{AppState, NowPlaying};
use crate::subtitles::{self, SubtitleStyle};
use crate::{playback, platform, secrets};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    version: &'static str,
    flatpak: bool,
    /// Running from the macOS app bundle.
    mac_app: bool,
    windows: bool,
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
    /// In-progress titles first, then the next episode of each followed show.
    next_up: Vec<BaseItem>,
    latest: Vec<BaseItem>,
}

/// One "Next Up" row: resume items (server order = most recent first), then
/// next-up episodes. One entry per series; dismissed episodes dropped.
pub fn merge_next_up(resume: Vec<BaseItem>, next_up: Vec<BaseItem>, hidden: &[String], limit: usize) -> Vec<BaseItem> {
    let mut seen_series = std::collections::HashSet::new();
    let mut seen_items = std::collections::HashSet::new();
    resume
        .into_iter()
        .chain(next_up)
        .filter(|i| !hidden.contains(&i.id))
        .filter(|i| seen_items.insert(i.id.clone()))
        .filter(|i| i.series_id.as_ref().is_none_or(|s| seen_series.insert(s.clone())))
        .take(limit)
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    autoplay_next: bool,
    trailers: bool,
    error_reports: bool,
    /// This build has somewhere to send them.
    error_reports_available: bool,
    /// Setting, and whether this system can do it at all.
    embedded_player: bool,
    embedded_available: bool,
    /// HDR plays in the window too; if not, it opens in mpv's own.
    hdr_in_app: bool,
    radarr: ArrSummary,
    sonarr: ArrSummary,
    bazarr: BazarrSummary,
    subtitle_style: SubtitleStyle,
    default_subtitle_style: SubtitleStyle,
    now_playing: Option<NowPlaying>,
}

/// Radarr/Sonarr settings as the Settings page shows them.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArrSummary {
    #[serde(flatten)]
    config: ArrConfig,
    has_key: bool,
    /// URL, key, profile and folder all set: titles can be added.
    ready: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BazarrSummary {
    url: String,
    has_key: bool,
}

impl ArrSummary {
    fn new(config: ArrConfig, has_key: bool) -> Self {
        Self { ready: has_key && config.ready(), config, has_key }
    }
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<Settings> {
    let (autoplay_next, trailers, embedded_player, subtitle_style, cfg_arr) = {
        let cfg = state.config.lock().await;
        (
            cfg.autoplay_next(),
            cfg.trailers(),
            cfg.embedded_player(),
            cfg.subtitle_style(),
            (cfg.radarr.clone(), cfg.sonarr.clone()),
        )
    };
    let bazarr = BazarrSummary {
        url: state.config.lock().await.bazarr_url.clone().unwrap_or_default(),
        has_key: crate::discover::api_key(&state, crate::bazarr::KEY_ACCOUNT).await.is_some(),
    };
    let cfg_arr = (
        ArrSummary::new(cfg_arr.0, crate::discover::arr_key(&state, Service::Radarr).await.is_some()),
        ArrSummary::new(cfg_arr.1, crate::discover::arr_key(&state, Service::Sonarr).await.is_some()),
    );
    let (cfg_arr, bazarr) = if state.is_admin() {
        (cfg_arr, bazarr)
    } else {
        let none = || ArrSummary::new(ArrConfig::default(), false);
        ((none(), none()), BazarrSummary { url: String::new(), has_key: false })
    };
    Ok(Settings {
        error_reports: state.config.lock().await.error_reports(),
        error_reports_available: crate::report::available(),
        autoplay_next,
        trailers,
        embedded_player,
        embedded_available: crate::player::embed::available(),
        hdr_in_app: crate::player::embed::available() && crate::player::embed::hdr_capable().await,
        radarr: cfg_arr.0,
        sonarr: cfg_arr.1,
        bazarr,
        subtitle_style,
        default_subtitle_style: SubtitleStyle::default(),
        now_playing: state.now_playing.lock().await.clone(),
    })
}

#[tauri::command]
pub async fn set_autoplay(state: State<'_, AppState>, enabled: bool) -> Result<()> {
    let mut cfg = state.config.lock().await;
    cfg.autoplay_next = Some(enabled);
    cfg.save(&state.config_dir)
}

#[tauri::command]
pub async fn set_error_reports(state: State<'_, AppState>, enabled: bool) -> Result<()> {
    crate::report::set_enabled(enabled);
    let mut cfg = state.config.lock().await;
    cfg.error_reports = Some(enabled);
    cfg.save(&state.config_dir)
}

#[tauri::command]
pub async fn set_trailers(state: State<'_, AppState>, enabled: bool) -> Result<()> {
    let mut cfg = state.config.lock().await;
    cfg.trailers = Some(enabled);
    cfg.save(&state.config_dir)
}

/// Streaming quality for this and later playbacks (the player then restarts
/// the current item at its position; see `PlayOptions::start_seconds`).
#[tauri::command]
pub async fn set_quality(state: State<'_, AppState>, quality: crate::quality::Quality) -> Result<()> {
    let mut cfg = state.config.lock().await;
    cfg.quality = Some(quality);
    cfg.save(&state.config_dir)
}

#[tauri::command]
pub async fn set_embedded_player(state: State<'_, AppState>, enabled: bool) -> Result<()> {
    let mut cfg = state.config.lock().await;
    cfg.embedded_player = Some(enabled);
    cfg.save(&state.config_dir)
}

/// From the player controls drawn over embedded video: keys (`keydown`,
/// `keyup`, `keypress`), `seek`, `quit`, and `set`/`cycle`/`add` on the
/// properties the controls change. Ignored when not embedded.
#[tauri::command]
pub async fn player_command(state: State<'_, AppState>, command: Vec<serde_json::Value>) -> Result<()> {
    const COMMANDS: [&str; 5] = ["keydown", "keyup", "keypress", "seek", "quit"];
    const PROPERTY_COMMANDS: [&str; 3] = ["set_property", "cycle", "add"];
    const PROPERTIES: [&str; 7] = ["pause", "volume", "mute", "aid", "sid", "speed", "fullscreen"];
    let name = |i: usize| command.get(i).and_then(|c| c.as_str());
    let ok = match name(0) {
        Some(c) if COMMANDS.contains(&c) => true,
        Some(c) if PROPERTY_COMMANDS.contains(&c) => name(1).is_some_and(|p| PROPERTIES.contains(&p)),
        _ => false,
    };
    if !ok {
        return Err(crate::error::AppError::Player("unsupported player command".into()));
    }
    state.player.input(serde_json::Value::Array(command)).await
}

/// Local path of the item's trailer, downloaded in the background on first
/// request (`None`: trailers off, or none available).
#[tauri::command]
pub async fn prepare_trailer(state: State<'_, AppState>, item_id: String) -> Result<Option<String>> {
    if !state.config.lock().await.trailers() {
        return Ok(None);
    }
    let client = state.client().await?;
    let mut item = client.item(&item_id).await?;
    // An episode (the home hero's next up) shows its show's trailer.
    if matches!(item.item_type.as_str(), "Episode" | "Season")
        && let Some(series_id) = item.series_id.clone()
    {
        item = client.item(&series_id).await?;
    }
    // Seerr's (TMDB's) trailers first: its list says each video's
    // resolution (best first), where Jellyfin's single link is often a
    // low-resolution upload. Jellyfin's links stay as the fallback.
    let mut urls = Vec::new();
    let media_type = match item.item_type.as_str() {
        "Movie" => Some("movie"),
        "Series" => Some("tv"),
        _ => None,
    };
    let tmdb_id = item.provider_ids.get("Tmdb").and_then(|v| v.parse::<u64>().ok());
    if let (Some(media_type), Some(tmdb_id)) = (media_type, tmdb_id)
        && let Ok(seerr) = crate::seerr::connect(&state, None).await
        && let Ok(details) = seerr.details(media_type, tmdb_id).await
    {
        urls = details.trailers;
    }
    urls.extend(item.remote_trailers.into_iter().map(|t| t.url));
    // "lib-": trailers cached under the bare id came from Jellyfin's link only.
    let path = state.trailers.get(&format!("lib-{}", item.id), &urls).await?;
    Ok(path.and_then(|p| state.trailers.url(&p)))
}

/// Save the signed-in user's subtitle style and apply it to the player live.
#[tauri::command]
pub async fn set_subtitle_style(state: State<'_, AppState>, style: SubtitleStyle) -> Result<SubtitleStyle> {
    let style = style.sanitized();
    {
        let mut cfg = state.config.lock().await;
        let user = cfg.session.as_ref().map(|s| s.user_id.clone()).ok_or(AppError::NotLoggedIn)?;
        cfg.subtitle_styles.insert(user, style.clone());
        cfg.save(&state.config_dir)?;
    }
    for (name, value) in style.mpv_properties() {
        state.player.set_property(name, value).await?;
    }
    Ok(style)
}

/// Change the current title's subtitle delay; the playback reporter saves it.
#[tauri::command]
pub async fn set_subtitle_delay(state: State<'_, AppState>, seconds: f64) -> Result<()> {
    if state.now_playing.lock().await.is_none() {
        return Err(AppError::Other("Nothing is playing".into()));
    }
    let seconds = subtitles::round_delay(seconds).clamp(-600.0, 600.0);
    state.player.set_property("sub-delay", serde_json::json!(seconds)).await
}

/// Newer release for this platform on GitHub (`None`: up to date).
#[tauri::command]
pub async fn check_update(state: State<'_, AppState>) -> Result<Option<crate::updates::UpdateInfo>> {
    crate::updates::check(&state.http).await
}

/// Download the release file and open it with the system installer.
#[tauri::command]
pub async fn install_update(app: tauri::AppHandle, state: State<'_, AppState>, info: UpdateArg) -> Result<String> {
    // Re-check rather than trusting what the page sends back.
    let latest = crate::updates::check(&state.http).await?.ok_or_else(|| AppError::Other("Already up to date".into()))?;
    if latest.version != info.version {
        return Err(AppError::Other("A different update is available now; check again".into()));
    }
    let path = crate::updates::download_and_open(&app, &state.http, &latest).await?;
    Ok(path.display().to_string())
}

#[derive(serde::Deserialize)]
pub struct UpdateArg {
    version: String,
}

#[tauri::command]
pub async fn app_info(state: State<'_, AppState>) -> Result<AppInfo> {
    Ok(AppInfo { version: env!("CARGO_PKG_VERSION"), flatpak: platform::is_flatpak(), mac_app: platform::mac_resources().is_some(), windows: cfg!(windows), tv: tv_mode_requested(), player: state.player.info().await })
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
    app: tauri::AppHandle,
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
    let is_admin = auth.user.policy.is_administrator;
    secrets::set_token(&server_url, &auth.user.id, &auth.access_token).await?;

    let session = SessionInfo {
        server_url: server_url.clone(),
        server_name: info.server_name,
        user_id: auth.user.id,
        user_name: auth.user.name,
        is_admin,
    };
    {
        let mut cfg = state.config.lock().await;
        cfg.session = Some(session.clone());
        cfg.last_server_url = Some(server_url);
        cfg.save(&state.config_dir)?;
    }
    *state.client.write().await = Some(client);
    state.admin.store(is_admin, Ordering::SeqCst);
    crate::seerr::reset(&state).await;
    // Sign in to Seerr while the password is at hand (only used if it has no
    // saved session), without holding up the app.
    tauri::async_runtime::spawn(async move {
        if crate::seerr::connect(&app.state::<AppState>(), Some(&password)).await.is_ok() {
            let _ = app.emit("seerr-ready", ());
        }
    });
    Ok(session)
}

/// Restore the saved session if its token is still in the keyring.
#[tauri::command]
pub async fn restore_session(state: State<'_, AppState>) -> Result<Option<SessionInfo>> {
    let (session, device_id) = {
        let cfg = state.config.lock().await;
        (cfg.session.clone(), cfg.device_id.clone())
    };
    let Some(mut session) = session else { return Ok(None) };
    let Some(token) = secrets::get_token(&session.server_url, &session.user_id).await? else {
        return Ok(None);
    };
    let client = JellyfinClient::new(state.http.clone(), &session.server_url, &device_id)?
        .with_session(&session.user_id, &token);
    // Rights may have changed; offline, the last known ones stand.
    if let Ok(Ok(me)) = tokio::time::timeout(std::time::Duration::from_secs(4), client.me()).await
        && me.policy.is_administrator != session.is_admin
    {
        session.is_admin = me.policy.is_administrator;
        let mut cfg = state.config.lock().await;
        cfg.session = Some(session.clone());
        cfg.save(&state.config_dir)?;
    }
    state.admin.store(session.is_admin, Ordering::SeqCst);
    *state.client.write().await = Some(client);
    Ok(Some(session))
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> Result<()> {
    let _ = state.player.stop().await;
    crate::seerr::sign_out(&state).await;
    state.admin.store(false, Ordering::SeqCst);
    if let Some(client) = state.client.write().await.take() {
        let _ = client.logout().await; // best effort: server may be unreachable
    }
    let mut cfg = state.config.lock().await;
    if let Some(s) = cfg.session.take() {
        state.snapshots.clear(&s.user_id);
        secrets::delete_token(&s.server_url, &s.user_id).await?;
    }
    cfg.save(&state.config_dir)
}

#[tauri::command]
pub async fn get_views(state: State<'_, AppState>) -> Result<Vec<BaseItem>> {
    let views = state.client().await?.views().await?;
    crate::snapshots::store(&state, "views", &views).await;
    Ok(views)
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
    let (resume, next_up, latest) = tokio::join!(c.resume(20), c.next_up(30), c.latest(None, 24));
    let hidden = state.config.lock().await.hidden_next_up.clone();
    let mut home = Home { next_up: merge_next_up(resume?, next_up?, &hidden, 24), latest: latest? };
    crate::stills::enrich(&state, &mut home.next_up).await;
    crate::stills::enrich(&state, &mut home.latest).await;
    crate::snapshots::store(&state, "home", &home).await;
    Ok(home)
}

#[tauri::command]
pub async fn get_item(state: State<'_, AppState>, item_id: String) -> Result<BaseItem> {
    state.client().await?.item(&item_id).await
}

/// Jellyfin index of the audio stream in the language last chosen for this
/// item's show (or movie), for the details page to preselect.
#[tauri::command]
pub async fn saved_audio_stream(state: State<'_, AppState>, item_id: String) -> Result<Option<i32>> {
    let item = state.client().await?.item(&item_id).await?;
    let language = state.config.lock().await.audio_languages.get(&subtitles::delay_key(&item)).cloned();
    Ok(item.media_sources.first().zip(language).and_then(|(source, language)| playback::audio_stream_in(source, &language)))
}

#[tauri::command]
pub async fn get_seasons(state: State<'_, AppState>, series_id: String) -> Result<Vec<BaseItem>> {
    state.client().await?.seasons(&series_id).await
}

#[tauri::command]
pub async fn get_episodes(state: State<'_, AppState>, series_id: String, season_id: String) -> Result<Vec<BaseItem>> {
    let mut episodes = state.client().await?.episodes(&series_id, &season_id).await?;
    crate::stills::enrich(&state, &mut episodes).await;
    Ok(episodes)
}

#[tauri::command]
pub async fn get_series_next_up(state: State<'_, AppState>, series_id: String) -> Result<Option<BaseItem>> {
    let mut next = state.client().await?.series_next_up(&series_id).await?;
    crate::stills::enrich(&state, next.as_mut_slice()).await;
    Ok(next)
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
    let mut items = state.client().await?.search(term, 60).await?;
    crate::stills::enrich(&state, &mut items).await;
    Ok(items)
}

#[tauri::command]
pub async fn mark_played(state: State<'_, AppState>, item_id: String, played: bool) -> Result<()> {
    let client = state.client().await?;
    client.set_played(&item_id, played).await?;
    if played {
        if let Ok(item) = client.item(&item_id).await {
            crate::discover::record_watched(&state, &client, &item).await;
        }
    }
    Ok(())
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
pub async fn play_item(app: tauri::AppHandle, item_id: String, options: Option<PlayOptions>) -> Result<()> {
    playback::start(app, item_id, options.unwrap_or_default()).await
}

#[tauri::command]
pub async fn stop_playback(state: State<'_, AppState>) -> Result<()> {
    state.player.stop().await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, series: Option<&str>) -> BaseItem {
        BaseItem { id: id.into(), series_id: series.map(Into::into), ..Default::default() }
    }

    #[test]
    fn next_up_merges_resume_first_one_per_series() {
        let resume = vec![item("movie", None), item("hxh-e4", Some("hxh"))];
        let next = vec![item("hxh-e4", Some("hxh")), item("arcane-e2", Some("arcane")), item("other-e1", Some("other"))];
        let ids: Vec<_> = merge_next_up(resume, next, &["other-e1".into()], 10).into_iter().map(|i| i.id).collect();
        assert_eq!(ids, ["movie", "hxh-e4", "arcane-e2"]);
    }
}
