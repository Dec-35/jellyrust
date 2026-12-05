#!/usr/bin/env bash
# Build JellyRust.app and a disk image for the Mac this runs on (macOS 15+,
# Apple Silicon or Intel). The app carries its own player stack under
# Contents/Resources/player (see src-tauri/src/platform.rs):
#   mpv.app   the mpv project's macOS build
#   config/   mpv.conf (shared with the Flatpak) + uosc
#   bin/      yt-dlp, deno and a small ffmpeg/ffprobe for trailers
# Writes jellyrust-<version>-<arch>.dmg at the repository root.
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT="$PWD"
CACHE="$ROOT/packaging/macos/.cache"

[ "$(uname -s)" = Darwin ] || { echo "this script needs macOS" >&2; exit 1; }
case "$(uname -m)" in
  arm64)
    ARCH=aarch64
    MPV_BUILD=macos-15-arm
    MPV_SHA=be1b8d2445e6880860869c080b8710dee189721f1fa4689840db6a2c10d7be69
    DENO_SHA=9f0bf660393da2eaff044cdc7444cb08c73f235849b61d224d825a194ce7c98e
    ;;
  x86_64)
    ARCH=x86_64
    MPV_BUILD=macos-15-intel
    MPV_SHA=2d2f34350ff844b6014c35f21ca142937275e19c0c673150a8564fcd2f3bfa14
    DENO_SHA=4b2f5edd2639b7470f034238b321d7002d8dfb4726d8558f52c17afac370eb2c
    ;;
  *) echo "unsupported processor $(uname -m)" >&2; exit 1 ;;
esac

# Same versions as packaging/linux/modules/.
MPV=0.42.0
UOSC=5.13.0
YTDLP=2026.11.23
DENO=2.9.8
FFMPEG=9.1

# fetch <url> <sha256> <file name in the cache>
fetch() {
  local dest="$CACHE/$3"
  if ! echo "$2  $dest" | shasum -a 256 -c - >/dev/null 2>&1; then
    curl -fSL --retry 3 -o "$dest" "$1"
    echo "$2  $dest" | shasum -a 256 -c -
  fi
}

mkdir -p "$CACHE"
fetch "https://github.com/mpv-player/mpv/releases/download/v$MPV/mpv-v$MPV-$MPV_BUILD.zip" \
  "$MPV_SHA" "mpv-$MPV-$ARCH.zip"
fetch "https://github.com/tomasklaen/uosc/releases/download/$UOSC/uosc.zip" \
  4be9da3289285300fa374496c3f1bfd7bb20ac08e890d25bd5a06b28eebe4882 "uosc-$UOSC.zip"
fetch "https://github.com/yt-dlp/yt-dlp/releases/download/$YTDLP/yt-dlp_macos" \
  57654854886d0398a798895aadf5173e2749fbb5e249b9f3728022ab376e11fb "yt-dlp-$YTDLP"
fetch "https://github.com/denoland/deno/releases/download/v$DENO/deno-$ARCH-apple-darwin.zip" \
  "$DENO_SHA" "deno-$DENO-$ARCH.zip"

# ffmpeg only merges trailer video + audio (stream copy), so it's built
# without external libraries, which keeps it a self-contained binary.
FFDIR="$CACHE/ffmpeg-$FFMPEG-$ARCH"
if [ ! -x "$FFDIR/ffmpeg" ] || [ ! -x "$FFDIR/ffprobe" ]; then
  fetch "https://ffmpeg.org/releases/ffmpeg-$FFMPEG.tar.xz" \
    1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433 "ffmpeg-$FFMPEG.tar.xz"
  src="$(mktemp -d)"
  tar -xf "$CACHE/ffmpeg-$FFMPEG.tar.xz" -C "$src" --strip-components=1
  (
    cd "$src"
    MACOSX_DEPLOYMENT_TARGET=15.0 ./configure \
      --disable-autodetect --disable-debug --disable-doc --disable-network \
      --disable-x86asm --disable-ffplay --disable-encoders --disable-devices
    make -j"$(sysctl -n hw.ncpu)" ffmpeg ffprobe
  )
  mkdir -p "$FFDIR"
  cp "$src/ffmpeg" "$src/ffprobe" "$FFDIR/"
  rm -rf "$src"
fi

pnpm tauri build --bundles app
APP="${CARGO_TARGET_DIR:-$ROOT/src-tauri/target}/release/bundle/macos/JellyRust.app"
PLAYER="$APP/Contents/Resources/player"
rm -rf "$PLAYER"
mkdir -p "$PLAYER/bin" "$PLAYER/config/script-opts"

# The zip holds a tarball, which preserves mpv.app's signature.
tmp="$(mktemp -d)"
unzip -q "$CACHE/mpv-$MPV-$ARCH.zip" -d "$tmp"
tar -xzf "$tmp/mpv.tar.gz" -C "$PLAYER"
rm -rf "$tmp"

unzip -q "$CACHE/uosc-$UOSC.zip" 'scripts/*' 'fonts/*' -d "$PLAYER/config"
rm -f "$PLAYER/config/scripts/uosc/bin/ziggy-linux" "$PLAYER/config/scripts/uosc/bin/ziggy-windows.exe"
chmod +x "$PLAYER/config/scripts/uosc/bin/ziggy-darwin"
cp packaging/macos/uosc.conf "$PLAYER/config/script-opts/uosc.conf"
# Vulkan is the Flatpak's choice; mpv picks the right API on macOS.
grep -v -e '^gpu-api=' -e '^#.*/app/' -e '^#.*\.var/app' packaging/linux/modules/mpv.conf >"$PLAYER/config/mpv.conf"

install -m755 "$CACHE/yt-dlp-$YTDLP" "$PLAYER/bin/yt-dlp"
unzip -q "$CACHE/deno-$DENO-$ARCH.zip" deno -d "$PLAYER/bin"
install -m755 "$FFDIR/ffmpeg" "$FFDIR/ffprobe" "$PLAYER/bin/"

# Ad-hoc signature over the finished bundle (the tools keep their own).
codesign --force --sign - "$APP"
codesign --verify --deep "$APP"

# Fail the build if a bundled tool can't run.
"$PLAYER/mpv.app/Contents/MacOS/mpv" --config-dir="$PLAYER/config" --version
"$PLAYER/bin/yt-dlp" --version
"$PLAYER/bin/deno" --version
"$PLAYER/bin/ffmpeg" -hide_banner -version
"$PLAYER/bin/ffprobe" -hide_banner -version
codesign --verify --deep "$APP" # running them must not have written into it

VERSION="$(node -p 'require("./src-tauri/tauri.conf.json").version')"
DMG="$ROOT/jellyrust-$VERSION-$ARCH.dmg"
stage="$(mktemp -d)"
ditto "$APP" "$stage/JellyRust.app"
ln -s /Applications "$stage/Applications"
# hdiutil occasionally reports "Resource busy" on CI runners.
for attempt in 1 2 3; do
  hdiutil create -volname JellyRust -srcfolder "$stage" -ov -format UDZO "$DMG" && break
  [ "$attempt" = 3 ] && exit 1
  sleep 5
done
rm -rf "$stage"
echo "Built $DMG"
