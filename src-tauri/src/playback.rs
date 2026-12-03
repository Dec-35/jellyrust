//! Reports one playback to Jellyfin (start / periodic progress / stopped) from
//! player events. This is what keeps resume points and watch history (and so
//! recommendations) up to date.

use std::time::{Duration, Instant};

use std::sync::atomic::Ordering::SeqCst;

use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::broadcast::{Receiver, error::RecvError};

use crate::jellyfin::{JellyfinClient, PlaybackReport};
use crate::player::{Player, PlayerEvent};
use crate::state::AppState;

const TICKS_PER_SECOND: f64 = 10_000_000.0;
const PROGRESS_EVERY: Duration = Duration::from_secs(10);

pub async fn report<R: Runtime>(
    app: AppHandle<R>,
    client: JellyfinClient,
    mut events: Receiver<PlayerEvent>,
    item_id: String,
    media_source_id: String,
    start_seconds: f64,
) {
    let mut r = PlaybackReport {
        item_id: item_id.clone(),
        media_source_id,
        play_session_id: uuid::Uuid::new_v4().simple().to_string(),
        position_ticks: (start_seconds * TICKS_PER_SECOND) as i64,
        is_paused: false,
    };
    let mut loaded = false;
    let mut last_progress = Instant::now();

    let log = |what: &str, res: crate::error::Result<()>| {
        if let Err(e) = res {
            eprintln!("[playback] {what} report failed: {e}");
        }
    };

    loop {
        let ev = match tokio::time::timeout(PROGRESS_EVERY, events.recv()).await {
            Err(_) => {
                // No events (e.g. paused): keep the server session alive.
                if loaded {
                    log("progress", client.report_progress(&r, "TimeUpdate").await);
                    last_progress = Instant::now();
                }
                continue;
            }
            Ok(Ok(ev)) => ev,
            Ok(Err(RecvError::Lagged(_))) => continue,
            Ok(Err(RecvError::Closed)) => PlayerEvent::Exited,
        };
        match ev {
            // Events before our file is loaded belong to the previous file.
            PlayerEvent::FileLoaded if !loaded => {
                loaded = true;
                app.state::<AppState>().playing.fetch_add(1, SeqCst);
                log("start", client.report_start(&r).await);
                last_progress = Instant::now();
            }
            PlayerEvent::Position(secs) if loaded => {
                r.position_ticks = (secs * TICKS_PER_SECOND) as i64;
                if last_progress.elapsed() >= PROGRESS_EVERY {
                    log("progress", client.report_progress(&r, "TimeUpdate").await);
                    last_progress = Instant::now();
                }
            }
            PlayerEvent::Paused(p) if loaded && p != r.is_paused => {
                r.is_paused = p;
                log("progress", client.report_progress(&r, if p { "Pause" } else { "Unpause" }).await);
                last_progress = Instant::now();
            }
            PlayerEvent::EndFile { .. } | PlayerEvent::FileLoaded if loaded => break,
            PlayerEvent::Exited => break,
            _ => {}
        }
    }

    if loaded {
        log("stopped", client.report_stopped(&r).await);
        let state = app.state::<AppState>();
        let still_playing = state.playing.fetch_sub(1, SeqCst) > 1;
        // Window was closed mid-playback: now that it's over, quit for real.
        if !still_playing && state.quit_when_idle.load(SeqCst) {
            let _ = state.player.stop().await;
            app.exit(0);
            return;
        }
    }
    let _ = app.emit("playback-stopped", &item_id);
}
