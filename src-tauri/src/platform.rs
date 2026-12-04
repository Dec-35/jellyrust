//! OS- and packaging-specific locations. Everything else is platform-agnostic.

use std::path::PathBuf;

pub const APP_ID: &str = "fr.akelio.JellyRust";

pub fn is_flatpak() -> bool {
    std::path::Path::new("/.flatpak-info").exists()
}

/// mpv binary: `JELLYRUST_MPV` override, then the copy bundled in the Flatpak,
/// then `mpv` from PATH (host dev builds).
pub fn mpv_binary() -> PathBuf {
    if let Some(p) = std::env::var_os("JELLYRUST_MPV") {
        return p.into();
    }
    if is_flatpak() {
        return "/app/bin/mpv".into();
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

/// yt-dlp (trailers): `JELLYRUST_YTDLP` override, the Flatpak's copy, else PATH.
pub fn ytdlp_binary() -> PathBuf {
    if let Some(p) = std::env::var_os("JELLYRUST_YTDLP") {
        return p.into();
    }
    if is_flatpak() {
        return "/app/bin/yt-dlp".into();
    }
    "yt-dlp".into()
}

/// Where settings live: one folder in the user's own config directory
/// (`~/.config/jellyrust`, `%APPDATA%\jellyrust`), shared by every build of the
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
