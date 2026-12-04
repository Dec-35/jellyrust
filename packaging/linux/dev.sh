#!/usr/bin/env bash
# Fast host dev loop: Vite hot reload for the UI (instant) and incremental
# debug Rust builds (seconds). mpv and yt-dlp come from the installed
# Flatpak, so nothing extra is needed on the host beyond webkit2gtk4.1-devel.
# Use build.sh (the Flatpak) to check the real sandboxed app.
set -euo pipefail
cd "$(dirname "$0")/../.."

flatpak info fr.akelio.JellyRust >/dev/null 2>&1 || {
  echo "Install the Flatpak once first: packaging/linux/build.sh" >&2
  exit 1
}

BIN=src-tauri/target/dev-bin
mkdir -p "$BIN"
# The app talks to mpv over a socket in the host's $XDG_RUNTIME_DIR/jellyrust,
# so the sandbox needs to see that directory.
cat > "$BIN/mpv" <<'SH'
#!/bin/sh
exec flatpak run --command=mpv --filesystem=xdg-run/jellyrust fr.akelio.JellyRust "$@"
SH
# Trailers are written to the host app's cache dir.
cat > "$BIN/yt-dlp" <<'SH'
#!/bin/sh
exec flatpak run --command=yt-dlp --filesystem=xdg-cache/fr.akelio.JellyRust fr.akelio.JellyRust "$@"
SH
chmod +x "$BIN/mpv" "$BIN/yt-dlp"

export JELLYRUST_MPV="$PWD/$BIN/mpv"
export JELLYRUST_YTDLP="$PWD/$BIN/yt-dlp"
[ -d node_modules ] || pnpm install
exec pnpm tauri dev "$@"
