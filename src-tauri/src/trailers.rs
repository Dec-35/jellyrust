//! Background trailers for detail pages. Jellyfin only has YouTube links
//! (`RemoteTrailers`), so the bundled yt-dlp (with deno for YouTube's JS
//! challenges, and ffmpeg to merge) downloads one into the cache; the page
//! plays the file through Tauri's asset protocol.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime};

use tokio::process::Command;
use tokio::sync::{Mutex, Semaphore};

use crate::error::{AppError, Result};
use crate::platform;

/// At most this many downloads at once (quick browsing queues the rest).
const PARALLEL: usize = 2;
const TIMEOUT: Duration = Duration::from_secs(180);
/// Cache size cap; the least recently watched trailers go first.
const CACHE_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
/// Up to 1080p: VP9 + Opus first (merged to WebM), else whatever is best.
/// macOS prefers H.264 + AAC: WebKit there plays it on every Mac.
const FORMAT: &str = if cfg!(target_os = "macos") {
    "bv*[height<=1080][vcodec^=avc1]+ba[acodec^=mp4a]/bv*[height<=1080]+ba/b[height<=1080]/b"
} else {
    "bv*[height<=1080][vcodec^=vp09]+ba[acodec=opus]/bv*[height<=1080]+ba/b[height<=1080]/b"
};
const EXTENSIONS: [&str; 2] = ["webm", "mp4"];

pub struct Trailers {
    dir: PathBuf,
    slots: Semaphore,
    /// One download per item at a time.
    locks: StdMutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Items whose trailers all failed this session (not retried).
    failed: StdMutex<HashSet<String>>,
    /// Base URL of the local server the page plays trailers from.
    base: std::sync::OnceLock<String>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Only YouTube links: that's what Jellyfin's providers return, and it
/// keeps yt-dlp away from arbitrary URLs in metadata.
fn youtube_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && matches!(u.host_str(), Some("www.youtube.com" | "youtube.com" | "m.youtube.com" | "youtu.be"))
    })
}

impl Trailers {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, slots: Semaphore::new(PARALLEL), locks: Default::default(), failed: Default::default(), base: Default::default() }
    }

    /// Start the local server trailers are played from. WebKitGTK's video
    /// player can't stream from Tauri's `asset://` scheme (the element fails
    /// with "source not supported"), but plays plain HTTP with ranges.
    /// Loopback only, on a random port, behind a random path segment.
    pub fn serve(&self) -> Result<()> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let token = uuid::Uuid::new_v4().simple().to_string();
        let _ = self.base.set(format!("http://127.0.0.1:{port}/{token}/"));
        let dir = self.dir.clone();
        tauri::async_runtime::spawn(async move {
            let Ok(listener) = tokio::net::TcpListener::from_std(listener) else { return };
            while let Ok((stream, _)) = listener.accept().await {
                let (dir, token) = (dir.clone(), token.clone());
                tokio::spawn(async move {
                    let _ = serve_one(stream, &dir, &token).await;
                });
            }
        });
        Ok(())
    }

    /// The URL the page plays a cached trailer file from.
    pub fn url(&self, path: &Path) -> Option<String> {
        let name = path.file_name()?.to_str()?;
        Some(format!("{}{name}", self.base.get()?))
    }

    fn cached(&self, item_id: &str) -> Option<PathBuf> {
        EXTENSIONS.iter().map(|ext| self.dir.join(format!("{item_id}.{ext}"))).find(|p| p.is_file())
    }

    /// Path of the item's trailer, downloading it first if needed.
    /// `Ok(None)` when it has no usable trailer.
    pub async fn get(&self, item_id: &str, urls: &[String]) -> Result<Option<PathBuf>> {
        if !valid_id(item_id) {
            return Err(AppError::Other("invalid item id".into()));
        }
        if let Some(p) = self.cached(item_id) {
            touch(&p);
            return Ok(Some(p));
        }
        let urls: Vec<_> = urls.iter().filter(|u| youtube_url(u)).collect();
        if urls.is_empty() || self.failed.lock().expect("lock").contains(item_id) {
            return Ok(None);
        }
        let lock = self.locks.lock().expect("lock").entry(item_id.to_owned()).or_default().clone();
        let _item = lock.lock().await;
        // Someone else may have finished it while we waited.
        if let Some(p) = self.cached(item_id) {
            return Ok(Some(p));
        }
        let _slot = self.slots.acquire().await.map_err(|e| AppError::Other(e.to_string()))?;
        for url in urls {
            match self.download(item_id, url).await {
                Ok(p) => {
                    self.prune().await;
                    return Ok(Some(p));
                }
                Err(e) => eprintln!("[trailers] {item_id}: {e}"),
            }
        }
        self.failed.lock().expect("lock").insert(item_id.to_owned());
        Ok(None)
    }

    async fn download(&self, item_id: &str, url: &str) -> Result<PathBuf> {
        let tmp = self.dir.join("partial");
        tokio::fs::create_dir_all(&tmp).await?;
        let mut cmd = Command::new(platform::ytdlp_binary());
        platform::no_console(&mut cmd);
        if let Some(path) = platform::ytdlp_path_env() {
            cmd.env("PATH", path);
        }
        let out = cmd
            .args(["--no-config", "--no-playlist", "--quiet", "--no-warnings", "--no-progress"])
            .args(["--format", FORMAT, "--merge-output-format", "webm/mp4", "--max-filesize", "300M"])
            .args(["--print", "after_move:filepath", "--paths"])
            .arg(&tmp)
            .args(["--output", &format!("{item_id}.%(ext)s"), "--", url])
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output();
        let out = tokio::time::timeout(TIMEOUT, out)
            .await
            .map_err(|_| AppError::Other("yt-dlp timed out".into()))?
            .map_err(|e| AppError::Other(format!("cannot run yt-dlp: {e}")))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(AppError::Other(format!("yt-dlp failed: {}", err.trim().lines().last().unwrap_or(""))));
        }
        let file = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        let ext = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_owned();
        if !file.starts_with(&tmp) || !EXTENSIONS.contains(&ext.as_str()) {
            return Err(AppError::Other(format!("unexpected yt-dlp output {}", file.display())));
        }
        let dest = self.dir.join(format!("{item_id}.{ext}"));
        tokio::fs::rename(&file, &dest).await?;
        Ok(dest)
    }

    /// Keep the cache under `CACHE_LIMIT`, dropping the least recently used.
    async fn prune(&self) {
        let dir = self.dir.clone();
        let _ = tokio::task::spawn_blocking(move || prune_dir(&dir, CACHE_LIMIT)).await;
    }
}

fn touch(path: &Path) {
    if let Ok(f) = std::fs::File::options().append(true).open(path) {
        let _ = f.set_modified(SystemTime::now());
    }
}

/// One request (connection closed after): `GET /{token}/{file}`, with an
/// optional `Range: bytes=start-[end]`.
async fn serve_one(mut stream: tokio::net::TcpStream, dir: &Path, token: &str) -> std::io::Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader};
    let mut reader = BufReader::new(&mut stream);
    let mut request = String::new();
    reader.read_line(&mut request).await?;
    let mut range = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("range")
        {
            range = parse_range(v.trim());
        }
    }
    let mut parts = request.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let file = target.strip_prefix('/').and_then(|t| t.strip_prefix(token)).and_then(|t| t.strip_prefix('/'));
    let path = file.filter(|f| servable(f)).map(|f| dir.join(f));
    let opened = match path {
        Some(p) if method == "GET" || method == "HEAD" => tokio::fs::File::open(p).await.ok(),
        _ => None,
    };
    let Some(mut f) = opened else {
        return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
    };
    let len = f.metadata().await?.len();
    let mime = if file.is_some_and(|f| f.ends_with(".mp4")) { "video/mp4" } else { "video/webm" };
    let (status, start, end) = match range {
        Some((s, e)) if s < len => ("206 Partial Content", s, e.unwrap_or(len - 1).min(len - 1)),
        Some(_) => {
            let head = format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{len}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return stream.write_all(head.as_bytes()).await;
        }
        None => ("200 OK", 0, len.saturating_sub(1)),
    };
    let count = if len == 0 { 0 } else { end - start + 1 };
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {count}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n"
    );
    if range.is_some() {
        head.push_str(&format!("Content-Range: bytes {start}-{end}/{len}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    if method == "GET" && count > 0 {
        f.seek(std::io::SeekFrom::Start(start)).await?;
        tokio::io::copy(&mut f.take(count), &mut stream).await?;
    }
    stream.shutdown().await
}

/// `bytes=start-` or `bytes=start-end` (the forms media players send).
fn parse_range(v: &str) -> Option<(u64, Option<u64>)> {
    let (start, end) = v.strip_prefix("bytes=")?.split_once('-')?;
    let start = start.trim().parse().ok()?;
    let end = if end.trim().is_empty() { None } else { Some(end.trim().parse().ok()?) };
    if end.is_some_and(|e| e < start) {
        return None;
    }
    Some((start, end))
}

/// Cached trailer names only: `<id>.webm|mp4`, no path parts.
fn servable(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, ext)| valid_id(stem) && EXTENSIONS.contains(&ext))
}

fn prune_dir(dir: &Path, limit: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), e.path()))
        })
        .collect();
    files.sort();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    for (_, len, path) in files {
        if total <= limit {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_only_cached_names_and_simple_ranges() {
        assert!(servable("lib-9b6618fe.webm"));
        assert!(!servable("../secret.webm"));
        assert!(!servable("a/b.webm"));
        assert!(!servable("x.txt"));
        assert_eq!(parse_range("bytes=0-"), Some((0, None)));
        assert_eq!(parse_range("bytes=10-19"), Some((10, Some(19))));
        assert_eq!(parse_range("bytes=-500"), None);
        assert_eq!(parse_range("bytes=9-3"), None);
    }

    #[test]
    fn accepts_only_youtube_links_and_safe_ids() {
        assert!(youtube_url("https://www.youtube.com/watch?v=geFtxCSz8xI"));
        assert!(youtube_url("https://youtu.be/geFtxCSz8xI"));
        assert!(!youtube_url("http://www.youtube.com/watch?v=x"));
        assert!(!youtube_url("https://evil.example/watch?v=x"));
        assert!(!youtube_url("--exec=rm"));
        assert!(valid_id("0123456789abcdef0123456789abcdef"));
        assert!(!valid_id("../x") && !valid_id(""));
    }

    #[test]
    fn prune_drops_oldest_first() {
        let dir = std::env::temp_dir().join(format!("jr-trailers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (i, name) in ["old.webm", "new.webm"].iter().enumerate() {
            let p = dir.join(name);
            std::fs::write(&p, vec![0u8; 100]).unwrap();
            let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 + i as u64);
            std::fs::File::options().append(true).open(&p).unwrap().set_modified(t).unwrap();
        }
        prune_dir(&dir, 150);
        assert!(!dir.join("old.webm").exists() && dir.join("new.webm").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
