//! OS- and packaging-specific locations. Everything else is platform-agnostic.

use std::path::{Path, PathBuf};

pub const APP_ID: &str = "fr.akelio.JellyRust";

pub fn is_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// `Contents/Resources` of the macOS app bundle this process runs from.
/// `None` on other systems and for unbundled (dev) builds.
pub fn mac_resources() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    resources_of(&std::env::current_exe().ok()?)
}

/// `X.app/Contents/MacOS/<exe>` → `X.app/Contents/Resources`.
fn resources_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    (macos.ends_with("Contents/MacOS")).then(|| contents.join("Resources"))
}

/// The player stack inside the macOS app (see `packaging/macos/build.sh`).
fn mac_player_dir() -> Option<PathBuf> {
    Some(mac_resources()?.join("player")).filter(|d| d.is_dir())
}

/// mpv binary: `JELLYRUST_MPV` override, then the copy bundled in the Flatpak
/// or macOS app, then `mpv` from PATH (host dev builds).
pub fn mpv_binary() -> PathBuf {
    if let Some(p) = std::env::var_os("JELLYRUST_MPV") {
        return p.into();
    }
    if is_flatpak() {
        return "/app/bin/mpv".into();
    }
    if let Some(dir) = mac_player_dir() {
        return dir.join("mpv.app/Contents/MacOS/mpv");
    }
    #[cfg(windows)]
    {
        if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
            let bundled = dir.join("mpv").join("mpv.exe");
            if bundled.exists() {
                return bundled;
            }
        }
        return "mpv.exe".into();
    }
    #[allow(unreachable_code)]
    "mpv".into()
}

/// Extra mpv arguments for the macOS app, which has no system config folder
/// like the Flatpak's `/app/etc/mpv`: use the bundled config and uosc, keep
/// mpv's writes out of the (signed) app, then apply the user's own overrides
/// from `<settings folder>/mpv/mpv.conf`.
pub fn mpv_extra_args() -> Vec<String> {
    let (Some(dir), Some(home)) = (mac_player_dir(), std::env::var_os("HOME").map(PathBuf::from)) else {
        return Vec::new();
    };
    let library = home.join("Library");
    let cache = library.join("Caches").join(APP_ID).join("mpv");
    let mut args = vec![
        format!("--config-dir={}", dir.join("config").display()),
        format!("--gpu-shader-cache-dir={}", cache.join("shaders").display()),
        format!("--icc-cache-dir={}", cache.join("icc").display()),
        format!("--watch-later-dir={}", cache.join("watch_later").display()),
    ];
    let user = library.join("Application Support/jellyrust/mpv/mpv.conf");
    if user.is_file() {
        args.push(format!("--include={}", user.display()));
    }
    args
}

/// `PATH` for yt-dlp in the macOS app, so it finds the bundled deno and
/// ffmpeg (apps started from Finder get a minimal `PATH`). `None` elsewhere.
pub fn ytdlp_path_env() -> Option<std::ffi::OsString> {
    let mut paths = vec![mac_player_dir()?.join("bin")];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    std::env::join_paths(paths).ok()
}

/// yt-dlp (trailers): `JELLYRUST_YTDLP` override, the bundled copy, else PATH.
pub fn ytdlp_binary() -> PathBuf {
    if let Some(p) = std::env::var_os("JELLYRUST_YTDLP") {
        return p.into();
    }
    if is_flatpak() {
        return "/app/bin/yt-dlp".into();
    }
    if let Some(dir) = mac_player_dir() {
        return dir.join("bin/yt-dlp");
    }
    "yt-dlp".into()
}

/// Where settings live: one folder in the user's own config directory
/// (`~/.config/jellyrust`, `~/Library/Application Support/jellyrust`,
/// `%APPDATA%\jellyrust`), shared by every build of the
/// app and kept when the app or its data is removed. `system_config` is what
/// Tauri reports, which inside Flatpak is the sandbox's private directory.
pub fn settings_dir(system_config: PathBuf) -> PathBuf {
    let base = if is_flatpak() {
        std::env::var_os("HOST_XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or(system_config)
    } else {
        system_config
    };
    base.join("jellyrust")
}

/// Private runtime directory for IPC sockets. Under Flatpak,
/// `$XDG_RUNTIME_DIR/app/<id>` is the sandbox's own writable runtime dir.
#[cfg(unix)]
pub fn runtime_dir() -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = if is_flatpak() { base.join("app").join(APP_ID) } else { base.join("jellyrust") };
    std::fs::create_dir_all(&dir)?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

/// mpv `--input-ipc-server` endpoint for this process.
#[cfg(unix)]
pub fn mpv_ipc_endpoint() -> std::io::Result<PathBuf> {
    Ok(runtime_dir()?.join(format!("mpv-{}.sock", std::process::id())))
}

#[cfg(windows)]
pub fn mpv_ipc_endpoint() -> std::io::Result<PathBuf> {
    Ok(PathBuf::from(format!(r"\\.\pipe\jellyrust-mpv-{}", std::process::id())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_app_bundle_resources() {
        let exe = Path::new("/Applications/JellyRust.app/Contents/MacOS/jellyrust");
        assert_eq!(resources_of(exe), Some("/Applications/JellyRust.app/Contents/Resources".into()));
        assert_eq!(resources_of(Path::new("/src/target/debug/jellyrust")), None);
    }
}
