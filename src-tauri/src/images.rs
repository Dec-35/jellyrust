//! `img://localhost/<itemId>/<imageType>?w=<px>&tag=<tag>` URI scheme.
//! The webview never talks to Jellyfin: images are fetched here with the
//! session token and cached on disk (keyed by Jellyfin's image tag, which
//! changes whenever the image does).

use tauri::http::{Request, Response, StatusCode, header};
use tauri::{AppHandle, Manager, Runtime};

use crate::state::AppState;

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
            return ok(bytes);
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
            ok(bytes)
        }
        Err(_) => error(StatusCode::NOT_FOUND),
    }
}

fn ok(bytes: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .header(header::CONTENT_TYPE, "image/webp")
        .header(header::CACHE_CONTROL, "max-age=31536000, immutable")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(bytes)
        .expect("valid response")
}
