# Windows packaging

`build.ps1` (PowerShell 7, run by CI on `windows-2025`) builds
`jellyrust-<version>-x86_64-setup.exe`, a per-user NSIS installer.

The app carries its player stack in `player/` next to `jellyrust.exe`
(`src-tauri/src/platform.rs` looks there):

- `mpv.exe`, `mpv.com`, `vulkan-1.dll`: the mpv project's MSVC build, for
  mpv's own window (when embedding is off) with uosc.
- `libmpv-2.dll`: mpv as a library, for video inside the app window
  (`src-tauri/src/player/embed.rs`, Windows section).
- `portable_config/`: the Flatpak's `mpv.conf` (minus the Vulkan choice),
  uosc and its settings. The user's overrides go in
  `%APPDATA%\jellyrust\mpv\mpv.conf`.
- `bin/`: yt-dlp, deno and ffmpeg/ffprobe, for trailers.

Every download is pinned by version and SHA-256 in `build.ps1`, at the same
versions as the Linux and macOS builds. `tauri.bundle.json` adds the
installer settings and the `player` resource on top of
`src-tauri/tauri.conf.json`.

To build by hand on Windows: install Node 24, pnpm 10 and Rust (MSVC), then
`pnpm install` and `pwsh packaging/windows/build.ps1`.

## HDR in the app window

The in-app player presents through a 10-bit flip-model swap chain, so HDR
video plays as HDR when Windows HDR is on (Settings → System → Display → Use
HDR) and is tone-mapped otherwise. If the video doesn't show under the
controls, start the app with `JELLYRUST_D3D11_FLIP=no` (the SDR-only
presentation of 2.3) and report it.
