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

/// The player stack next to the Windows app (see `packaging/windows/build.ps1`):
///   mpv.exe, libmpv-2.dll   mpv and the library for embedded video
///   portable_config/        mpv.conf + uosc (mpv.exe reads it by itself)
///   bin/                    yt-dlp, deno and ffmpeg for trailers
fn windows_player_dir() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join("player")).filter(|d| d.is_dir())
}

/// Bundled mpv config folder, where there is no system one (macOS, Windows).
fn bundled_mpv_config() -> Option<PathBuf> {
    mac_player_dir().map(|d| d.join("config")).or_else(|| windows_player_dir().map(|d| d.join("portable_config")))
}

/// The user's own mpv.conf overrides, in the settings folder.
fn user_mpv_conf() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")
    };
    Some(base.join("jellyrust/mpv/mpv.conf")).filter(|p| p.is_file())
}

/// libmpv to load for embedded video: the bundled copy first, then the
/// system's by name.
pub fn libmpv_candidates(names: &[&str]) -> Vec<std::ffi::OsString> {
    let mut out = Vec::new();
    if let Some(p) = std::env::var_os("JELLYRUST_LIBMPV") {
        out.push(p);
    }
    if let Some(dir) = windows_player_dir() {
        out.extend(names.iter().map(|n| dir.join(n).into_os_string()));
    }
    if let Some(dir) = mac_player_dir() {
        out.extend(names.iter().map(|n| dir.join("lib").join(n).into_os_string()));
    }
    out.extend(names.iter().map(|n| n.into()));
    out
}

/// Options for libmpv (embedded video) where mpv's config isn't in a system
/// folder: the bundled config, then the user's overrides.
pub fn libmpv_options() -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(dir) = bundled_mpv_config() {
        out.push(("config-dir", dir.display().to_string()));
    }
    if let Some(user) = user_mpv_conf() {
        out.push(("include", user.display().to_string()));
    }
    out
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
    if let Some(dir) = windows_player_dir() {
        return dir.join("mpv.exe");
    }
    if cfg!(windows) { "mpv.exe".into() } else { "mpv".into() }
}

/// Extra mpv arguments for the macOS app, which has no system config folder
/// like the Flatpak's `/app/etc/mpv`: use the bundled config and uosc, keep
/// mpv's writes out of the (signed) app, then apply the user's own overrides
/// from `<settings folder>/mpv/mpv.conf`.
pub fn mpv_extra_args() -> Vec<String> {
    if windows_player_dir().is_some() {
        // mpv.exe reads portable_config next to it; add the user's overrides.
        return user_mpv_conf().map(|u| vec![format!("--include={}", u.display())]).unwrap_or_default();
    }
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

/// `PATH` for yt-dlp in the macOS and Windows apps, so it finds the bundled
/// deno and ffmpeg (apps started from Finder get a minimal `PATH`). `None`
/// elsewhere.
pub fn ytdlp_path_env() -> Option<std::ffi::OsString> {
    let mut paths = vec![mac_player_dir().or_else(windows_player_dir)?.join("bin")];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    std::env::join_paths(paths).ok()
}

/// Run a helper without a console window popping up (Windows: yt-dlp and
/// mpv.com are console programs). No-op elsewhere.
pub fn no_console(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// mpv for `--version`: on Windows mpv.exe is a GUI program that prints
/// nothing; the console wrapper mpv.com next to it does.
pub fn mpv_console_binary() -> PathBuf {
    let mpv = mpv_binary();
    let com = mpv.with_extension("com");
    if cfg!(windows) && com.is_file() { com } else { mpv }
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
    if let Some(dir) = windows_player_dir() {
        return dir.join("bin").join("yt-dlp.exe");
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
