//! `img://localhost/<itemId>/<imageType>?w=<px>&tag=<tag>` URI scheme.
//! The webview never talks to Jellyfin: images are fetched here with the
//! session token and cached on disk (keyed by Jellyfin's image tag, which
//! changes whenever the image does).
//! `img://localhost/tmdb/<file>?w=<px>` serves TMDB posters the same way.

use tauri::http::{Request, Response, StatusCode, header};
use tauri::{AppHandle, Manager, Runtime};

use crate::state::AppState;
use crate::tmdb;

const IMAGE_TYPES: &[&str] = &["Primary", "Backdrop", "Thumb", "Logo", "Banner"];
const MAX_WIDTH: u32 = 3840;

fn is_token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn error(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder().status(status).body(Vec::new()).expect("static response")
}

pub async fn handle<R: Runtime>(app: &AppHandle<R>, req: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let uri = req.uri();
    let mut parts = uri.path().trim_start_matches('/').split('/');
    let (Some(item_id), Some(kind), None) = (parts.next(), parts.next(), parts.next()) else {
        return error(StatusCode::BAD_REQUEST);
    };
    if item_id == "tmdb" {
        return tmdb_image(app, kind, uri.query().unwrap_or("")).await;
    }
    if !is_token(item_id) || !IMAGE_TYPES.contains(&kind) {
        return error(StatusCode::BAD_REQUEST);
    }
    let (mut width, mut tag) = (400u32, None::<String>);
    for (k, v) in url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes()) {
        match &*k {
            "w" => width = v.parse().unwrap_or(400).clamp(32, MAX_WIDTH),
            "tag" if is_token(&v) => tag = Some(v.into_owned()),
            _ => {}
        }
    }

    let state = app.state::<AppState>();
    let cache_file = tag.as_ref().map(|t| state.image_cache.join(format!("{item_id}-{kind}-{width}-{t}.webp")));
    if let Some(path) = &cache_file {
        if let Ok(bytes) = tokio::fs::read(path).await {
            return ok(bytes, "image/webp");
        }
    }

    let Ok(client) = state.client().await else { return error(StatusCode::UNAUTHORIZED) };
    match client.image(item_id, kind, width, tag.as_deref()).await {
        Ok(bytes) => {
            if let Some(path) = cache_file {
                let _ = tokio::fs::create_dir_all(&state.image_cache).await;
                let tmp = path.with_extension("tmp");
                if tokio::fs::write(&tmp, &bytes).await.is_ok() {
                    let _ = tokio::fs::rename(&tmp, &path).await;
                }
            }
            ok(bytes, "image/webp")
        }
        Err(e) => {
            log::warn!("{e}");
            error(StatusCode::NOT_FOUND)
        }
    }
}

/// TMDB poster, at the smallest TMDB size covering the requested width.
async fn tmdb_image<R: Runtime>(app: &AppHandle<R>, file: &str, query: &str) -> Response<Vec<u8>> {
    if !tmdb::is_image_file(file) {
        return error(StatusCode::BAD_REQUEST);
    }
    let width: u32 = url::form_urlencoded::parse(query.as_bytes())
        .find(|(k, _)| k == "w")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(342);
    let size = [92, 154, 185, 342, 500, 780, 1280].into_iter().find(|s| *s >= width).map_or("original".into(), |s| format!("w{s}"));
    let mime = match file.rsplit_once('.').map(|(_, e)| e) {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    };
    let state = app.state::<AppState>();
    let path = state.image_cache.join(format!("tmdb-{size}-{file}"));
    if let Ok(bytes) = tokio::fs::read(&path).await {
        return ok(bytes, mime);
    }
    let res = state.http.get(format!("{}{size}/{file}", tmdb::IMAGE_BASE)).send().await;
    let Ok(res) = res.and_then(|r| r.error_for_status()) else { return error(StatusCode::NOT_FOUND) };
    let Ok(bytes) = res.bytes().await else { return error(StatusCode::BAD_GATEWAY) };
    let _ = tokio::fs::create_dir_all(&state.image_cache).await;
    let tmp = path.with_extension("tmp");
    if tokio::fs::write(&tmp, &bytes).await.is_ok() {
        let _ = tokio::fs::rename(&tmp, &path).await;
    }
    ok(bytes.to_vec(), mime)
}

fn ok(bytes: Vec<u8>, mime: &str) -> Response<Vec<u8>> {
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "max-age=31536000, immutable")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(bytes)
        .expect("valid response")
}
