//! TMDB stills for episodes, through Seerr. Jellyfin's episode images are
//! often generic placeholders, so with a Seerr every episode list the app
//! shows gets TMDB's still for it (`BaseItem::tmdb_still`). Lookups are cached for the
//! session: show → TMDB id, then (show, season) → stills.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use crate::jellyfin::models::BaseItem;
use crate::jellyfin::JellyfinClient;
use crate::state::AppState;
use crate::seerr::Seerr;

type Stills = Arc<HashMap<i32, String>>;

/// Jellyfin series id → TMDB id (None: the show has none).
static SHOWS: LazyLock<Mutex<HashMap<String, Option<u64>>>> = LazyLock::new(Default::default);
/// (TMDB id, season number) → stills by episode number.
static SEASONS: LazyLock<Mutex<HashMap<(u64, i32), Stills>>> = LazyLock::new(Default::default);

/// Don't hold a page back for long on a slow Seerr: it gets Jellyfin's images.
const BUDGET: Duration = Duration::from_secs(4);

/// Fill `tmdb_still` on the episodes among `items`.
pub async fn enrich(state: &AppState, items: &mut [BaseItem]) {
    let mut keys: Vec<(String, i32)> = items.iter().filter_map(key).collect();
    if keys.is_empty() {
        return;
    }
    // Signing in must not hold the page back either.
    let Ok(Ok(seerr)) = tokio::time::timeout(BUDGET, crate::seerr::connect(state, None)).await else { return };
    let Ok(client) = state.client().await else { return };
    keys.sort();
    keys.dedup();

    let mut tasks = tokio::task::JoinSet::new();
    for (series_id, season) in keys {
        let (seerr, client) = (seerr.clone(), client.clone());
        tasks.spawn(async move {
            let stills = season_stills(&seerr, &client, &series_id, season).await;
            ((series_id, season), stills)
        });
    }
    let mut found = HashMap::new();
    let _ = tokio::time::timeout(BUDGET, async {
        while let Some(done) = tasks.join_next().await {
            if let Ok((k, Some(stills))) = done {
                found.insert(k, stills);
            }
        }
    })
    .await;
    // Late answers still fill the cache, for next time.
    tasks.detach_all();

    for item in items.iter_mut() {
        if let (Some(k), Some(n)) = (key(item), item.index_number) {
            item.tmdb_still = found.get(&k).and_then(|s| s.get(&n)).cloned();
        }
    }
}

fn key(item: &BaseItem) -> Option<(String, i32)> {
    (item.item_type == "Episode").then_some(())?;
    Some((item.series_id.clone()?, item.parent_index_number?))
}

async fn season_stills(seerr: &Seerr, client: &JellyfinClient, series_id: &str, season: i32) -> Option<Stills> {
    let cached = SHOWS.lock().unwrap().get(series_id).copied();
    let tv_id = match cached {
        Some(id) => id?,
        None => {
            let show = client.item(series_id).await.ok()?;
            let id = show.provider_ids.get("Tmdb").and_then(|v| v.parse().ok());
            SHOWS.lock().unwrap().insert(series_id.to_owned(), id);
            id?
        }
    };
    if let Some(s) = SEASONS.lock().unwrap().get(&(tv_id, season)) {
        return Some(s.clone());
    }
    // Errors aren't cached: the next page tries again.
    let stills = Arc::new(seerr.season_stills(tv_id, season).await.ok()?);
    SEASONS.lock().unwrap().insert((tv_id, season), stills.clone());
    Some(stills)
}
