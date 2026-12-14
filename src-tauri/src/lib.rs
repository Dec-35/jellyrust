mod arr;
mod bazarr;
mod commands;
mod discover;
mod downloads;
mod config;
mod error;
mod history;
mod images;
mod jellyfin;
mod playback;
mod requests;
mod platform;
mod quality;
mod report;
mod player;
mod secrets;
mod seerr;
mod snapshots;
mod speed;
mod state;
mod stills;
mod subtitles;
mod taste;
mod tmdb;
mod trailers;
mod updates;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

use tauri::{Manager, WindowEvent};
use tokio::sync::{Mutex, RwLock};

use crate::config::Config;
use crate::player::Player;
use crate::player::mpv::MpvPlayer;
use crate::state::AppState;

/// Bring the (possibly hidden) window back and keep the app running.
fn show_main_window(app: &tauri::AppHandle) {
    app.state::<AppState>().quit_when_idle.store(false, SeqCst);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    report::install();
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        // A second launch focuses the existing (possibly hidden) window.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .setup(|app| {
            let config_dir = config::shared_dir(
                platform::settings_dir(app.path().config_dir()?),
                app.path().app_config_dir()?,
            );
            let image_cache = app.path().app_cache_dir()?.join("images");
            let trailer_cache = app.path().app_cache_dir()?.join("trailers");
            let snapshot_dir = app.path().app_cache_dir()?.join("snapshots");
            let http = reqwest::Client::builder()
                .user_agent(concat!("JellyRust/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(60))
                .build()?;
            if commands::tv_mode_requested() {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_fullscreen(true);
                }
            }
            let config = Config::load(&config_dir);
            report::start(&app.path().app_cache_dir()?.join("reports"), config.error_reports());
            tauri::async_runtime::spawn(report::send_queued(http.clone()));
            app.manage(AppState {
                http,
                config: Mutex::new(config),
                config_dir,
                client: RwLock::new(None),
                admin: AtomicBool::new(false),
                seerr: Default::default(),
                titles: Default::default(),
                player: MpvPlayer::new(),
                image_cache,
                playing: AtomicUsize::new(0),
                quit_when_idle: AtomicBool::new(false),
                    now_playing: Mutex::new(None),
                    trailers: trailers::Trailers::new(trailer_cache),
                    api_keys: Mutex::new(Default::default()),
                    owned_tmdb: Mutex::new(None),
                    recommendations: Mutex::new(None),
                    history_lock: Mutex::new(()),
                    requests_lock: Mutex::new(()),
                    speeds: Default::default(),
                    posters: Default::default(),
                    snapshots: snapshots::Snapshots::new(snapshot_dir),
                    trending: Mutex::new(Default::default()),
            });
            if let Err(e) = app.state::<AppState>().trailers.serve() {
                log::error!("local server: {e}");
            }
            // The TMDB key of earlier versions is no longer used.
            tauri::async_runtime::spawn(async {
                let _ = secrets::set_api_key("tmdb:api-key", None).await;
            });
            discover::spawn_history_sync(app.handle().clone());
            downloads::spawn_arrival_watch(app.handle().clone());
            if let Some(w) = app.get_webview_window("main") {
                // Without it, everything plays in mpv's own window.
                if let Err(e) = player::embed::install(&w) {
                    log::error!("{e}");
                }
            }
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("img", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                responder.respond(images::handle(&app, request).await);
            });
        })
        // Closing the window quits the app, playback included: the window
        // goes at once, playback stops, and the app exits once the stop has
        // reached Jellyfin (the reporter exits on `quit_when_idle`), or after
        // a few seconds at most.
        .on_window_event(|window, event| {
            let WindowEvent::CloseRequested { api, .. } = event else { return };
            api.prevent_close();
            let _ = window.hide();
            let app = window.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = app.state::<AppState>();
                state.quit_when_idle.store(true, SeqCst);
                let playing = state.playing.load(SeqCst) > 0;
                let _ = state.player.stop().await;
                if playing {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
                // Reopened meanwhile (second launch): keep running.
                if app.state::<AppState>().quit_when_idle.load(SeqCst) {
                    app.exit(0);
                }
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::last_server_url,
            commands::server_info,
            commands::login,
            commands::restore_session,
            commands::logout,
            commands::get_views,
            commands::get_library_items,
            commands::get_home,
            commands::get_item,
            commands::get_seasons,
            commands::saved_audio_stream,
            commands::get_episodes,
            commands::get_series_next_up,
            commands::get_similar,
            commands::search,
            commands::set_fullscreen,
            commands::mark_played,
            commands::reset_progress,
            commands::hide_from_next_up,
            commands::play_item,
            commands::stop_playback,
            commands::get_settings,
            commands::set_autoplay,
            commands::set_subtitle_style,
            commands::set_subtitle_delay,
            commands::set_trailers,
            commands::set_embedded_player,
            commands::set_quality,
            commands::player_command,
            commands::prepare_trailer,
            discover::search_missing,
            discover::tmdb_details,
            discover::prepare_tmdb_trailer,
            discover::get_recommendations,
            discover::arr_connect,
            discover::arr_options,
            discover::arr_set_defaults,
            discover::arr_disconnect,
            discover::arr_releases,
            discover::arr_grab,
            discover::disk_usage,
            discover::library_recommendations,
            discover::get_trending,
            snapshots::get_snapshot,
            taste::set_opinion,
            taste::get_opinion,
            taste::get_disliked,
            downloads::get_downloads,
            downloads::remove_download,
            downloads::search_request,
            downloads::forget_request,
            bazarr::bazarr_connect,
            bazarr::bazarr_disconnect,
            bazarr::subtitles_overview,
            bazarr::subtitles_search,
            bazarr::subtitles_download,
            bazarr::subtitles_auto,
            seerr::commands::get_access,
            seerr::commands::set_requests_url,
            seerr::commands::seerr_sign_in,
            seerr::commands::request_state,
            seerr::commands::request_servers,
            seerr::commands::request_media,
            seerr::commands::my_requests,
            seerr::commands::cancel_request,
            commands::check_update,
            commands::install_update,
            commands::set_error_reports,
            report::report_error,
        ])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|_app, _event| {
            if matches!(_event, tauri::RunEvent::Exit) {
                report::finish();
            }
            #[cfg(target_os = "macos")]
            match _event {
                // Dock icon clicked while hidden to finish playback.
                tauri::RunEvent::Reopen { .. } => show_main_window(_app),
                // Cmd+Q skips the window's close handler: don't leave mpv behind.
                tauri::RunEvent::Exit => {
                    let _ = tauri::async_runtime::block_on(_app.state::<AppState>().player.stop());
                }
                _ => {}
            }
        });
}
