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
        Self { dir, slots: Semaphore::new(PARALLEL), locks: Default::default(), failed: Default::default() }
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
