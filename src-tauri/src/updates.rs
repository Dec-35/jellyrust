//! Update check against the project's GitHub releases. The app downloads the
//! release file for its platform and hands it to the system installer
//! (KDE Discover / GNOME Software for the Flatpak, Finder for the macOS disk
//! image, later the Windows installer), so it needs no permission to modify
//! itself.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::io::AsyncWriteExt;

use crate::error::{AppError, Result};
use crate::platform;

const LATEST: &str = "https://api.github.com/repos/Dec-35/jellyrust/releases/latest";
/// Release files are only fetched from GitHub.
const DOWNLOAD_HOSTS: [&str; 2] = ["github.com", "objects.githubusercontent.com"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current: String,
    pub notes: String,
    pub page_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub size: u64,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

/// `v1.2.3` / `1.2.3` → (1, 2, 3); pre-release suffixes ignored.
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches('v');
    let core = v.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    Some((parts.next()??, parts.next().flatten().unwrap_or(0), parts.next().flatten().unwrap_or(0)))
}

/// The release file this build can install, if any.
fn asset_for_platform(assets: &[GhAsset]) -> Option<&GhAsset> {
    let arch = std::env::consts::ARCH;
    let wanted = |name: &str| {
        let n = name.to_ascii_lowercase();
        if cfg!(windows) {
            (n.ends_with(".msi") || n.ends_with("-setup.exe")) && (n.contains("x64") || n.contains(arch))
        } else if platform::mac_resources().is_some() {
            n.ends_with(".dmg") && n.contains(arch)
        } else if platform::is_flatpak() {
            n.ends_with(".flatpak") && n.contains(arch)
        } else {
            false // host dev builds don't self-update
        }
    };
    assets.iter().find(|a| wanted(&a.name))
}

/// Newer release for this platform, or `None` when up to date.
pub async fn check(http: &reqwest::Client) -> Result<Option<UpdateInfo>> {
    let res = http.get(LATEST).header("Accept", "application/vnd.github+json").send().await?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None); // no releases yet (or the repo isn't public)
    }
    let rel: GhRelease = res.error_for_status()?.json().await?;
    let current = env!("CARGO_PKG_VERSION");
    let (Some(latest), Some(mine)) = (parse_version(&rel.tag_name), parse_version(current)) else { return Ok(None) };
    if rel.draft || rel.prerelease || latest <= mine {
        return Ok(None);
    }
    let Some(asset) = asset_for_platform(&rel.assets) else { return Ok(None) };
    Ok(Some(UpdateInfo {
        version: rel.tag_name.trim_start_matches('v').to_owned(),
        current: current.to_owned(),
        notes: rel.body.unwrap_or_default(),
        page_url: rel.html_url,
        asset_name: asset.name.clone(),
        asset_url: asset.browser_download_url.clone(),
        size: asset.size,
    }))
}

fn safe_file_name(name: &str) -> bool {
    !name.is_empty() && name.len() < 128 && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// Download the update (emitting `update-progress` 0..1) and open it with
/// the system installer. Returns the downloaded file's path.
pub async fn download_and_open<R: Runtime>(app: &AppHandle<R>, http: &reqwest::Client, info: &UpdateInfo) -> Result<PathBuf> {
    let url = url::Url::parse(&info.asset_url).map_err(|e| AppError::Other(e.to_string()))?;
    if url.scheme() != "https" || !url.host_str().is_some_and(|h| DOWNLOAD_HOSTS.contains(&h)) {
        return Err(AppError::Other("unexpected download location".into()));
    }
    if !safe_file_name(&info.asset_name) {
        return Err(AppError::Other("unexpected file name".into()));
    }
    let dir = app.path().app_cache_dir().map_err(|e| AppError::Other(e.to_string()))?.join("updates");
    tokio::fs::create_dir_all(&dir).await?;
    let dest = dir.join(&info.asset_name);
    let part = dir.join(format!("{}.part", info.asset_name));

    let mut res = http.get(url).timeout(std::time::Duration::from_secs(1800)).send().await?.error_for_status()?;
    let total = res.content_length().unwrap_or(info.size).max(1);
    let mut file = tokio::fs::File::create(&part).await?;
    let (mut done, mut last) = (0u64, 0.0f64);
    while let Some(chunk) = res.chunk().await? {
        file.write_all(&chunk).await?;
        done += chunk.len() as u64;
        let p = done as f64 / total as f64;
        if p - last >= 0.01 {
            last = p;
            let _ = app.emit("update-progress", p.min(1.0));
        }
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&part, &dest).await?;
    let _ = app.emit("update-progress", 1.0);
    open_installer(&dest)?;
    Ok(dest)
}

/// Hand the file to whatever the desktop uses to install it.
fn open_installer(path: &std::path::Path) -> Result<()> {
    #[cfg(windows)]
    let cmd = std::process::Command::new("explorer").arg(path).spawn();
    // Inside Flatpak, xdg-open goes through the OpenURI portal.
    // Mounts the disk image; the user drags the new app into Applications.
    #[cfg(target_os = "macos")]
    let cmd = std::process::Command::new("open").arg(path).spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let cmd = std::process::Command::new("xdg-open").arg(path).spawn();
    cmd.map(|_| ()).map_err(|e| AppError::Other(format!("cannot open the installer: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_version("1.10"), Some((1, 10, 0)));
        assert_eq!(parse_version("v2.0.1-beta.1"), Some((2, 0, 1)));
        assert!(parse_version("v0.10.0") > parse_version("v0.9.9"));
        assert_eq!(parse_version("nightly"), None);
    }

    #[test]
    fn file_names() {
        assert!(safe_file_name("jellyrust-0.2.0-x86_64.flatpak"));
        assert!(!safe_file_name("../evil.flatpak") && !safe_file_name("a b"));
    }
}
