#!/usr/bin/env bash
# Build JellyRust.app and a disk image for the Mac this runs on (macOS 15+,
# Apple Silicon or Intel). The app carries its own player stack under
# Contents/Resources/player (see src-tauri/src/platform.rs):
#   mpv.app   the mpv project's macOS build
#   lib/      libmpv (Homebrew's build) and the libraries it needs, for
#             video inside the app window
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
# FreeType matches the one in mpv.app (see below), libpng and brotli its deps.
FREETYPE=2.15.0
LIBPNG=1.6.59
BROTLI=1.2.0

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

# mpv.app's libfreetype (arm64) requires /usr/lib/libhvf.dylib, which only
# exists from macOS 15.4: mpv aborts at launch on 15.0-15.3. Rebuild the same
# version without it. Only headers are needed from libpng and brotli; the
# libraries linked are the ones already in mpv.app.
fetch "https://download.savannah.gnu.org/releases/freetype/freetype-$FREETYPE.tar.xz" \
  93cd47eb719c325107f2d3cf087d06299e944c3b48a40b55537302304dea1dd5 "freetype-$FREETYPE.tar.xz"
fetch "https://github.com/pnggroup/libpng/archive/refs/tags/v$LIBPNG.tar.gz" \
  2540302a1844ad2b2b501977abecfa850f265f97b78f065a712ab4074a89f5b5 "libpng-$LIBPNG.tar.gz"
fetch "https://github.com/google/brotli/archive/refs/tags/v$BROTLI.tar.gz" \
  816c96e8e8f193b40151dad7e8ff37b1221d019dbcb9c35cd3fadbfe6477dfec "brotli-$BROTLI.tar.gz"

# build_freetype <mpv.app's lib folder> <output file>
build_freetype() {
  local libs="$1" out="$2" work
  work="$(mktemp -d)"
  mkdir -p "$work/freetype" "$work/libpng" "$work/brotli"
  tar -xf "$CACHE/freetype-$FREETYPE.tar.xz" -C "$work/freetype" --strip-components=1
  tar -xzf "$CACHE/libpng-$LIBPNG.tar.gz" -C "$work/libpng" --strip-components=1
  tar -xzf "$CACHE/brotli-$BROTLI.tar.gz" -C "$work/brotli" --strip-components=1
  cp "$work/libpng/scripts/pnglibconf.h.prebuilt" "$work/libpng/pnglibconf.h"
  # libtool silently drops libraries given as full paths, so use -L/-l.
  mkdir "$work/lib"
  ln -s "$libs/libpng16.16.dylib" "$work/lib/libpng16.dylib"
  ln -s "$libs/libbrotlidec.1.dylib" "$work/lib/libbrotlidec.dylib"
  (
    cd "$work/freetype"
    # ac_cv_header_hvf_Scaler_h=no: pretend the SDK has no HVF.
    MACOSX_DEPLOYMENT_TARGET=15.0 ac_cv_header_hvf_Scaler_h=no \
      LIBPNG_CFLAGS="-I$work/libpng" LIBPNG_LIBS="-L$work/lib -lpng16" \
      BROTLI_CFLAGS="-I$work/brotli/c/include" BROTLI_LIBS="-L$work/lib -lbrotlidec" \
      ./configure --disable-static --enable-shared --with-zlib=yes --with-bzip2=yes \
      --with-png=yes --with-brotli=yes --with-harfbuzz=no
    make -j"$(sysctl -n hw.ncpu)"
  )
  cp "$work/freetype/objs/.libs/libfreetype.6.dylib" "$out"
  install_name_tool -id @executable_path/lib/libfreetype.6.dylib "$out"
  rm -rf "$work"
}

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

MPV_LIBS="$PLAYER/mpv.app/Contents/MacOS/lib"
if otool -L "$MPV_LIBS/libfreetype.6.dylib" | grep -q libhvf; then
  FREETYPE_LIB="$CACHE/libfreetype-$FREETYPE-$ARCH.dylib"
  [ -f "$FREETYPE_LIB" ] || build_freetype "$MPV_LIBS" "$FREETYPE_LIB"
  cp -f "$FREETYPE_LIB" "$MPV_LIBS/libfreetype.6.dylib"
  codesign --force --sign - "$MPV_LIBS/libfreetype.6.dylib"
  # Reseal mpv.app around the replaced library.
  codesign --force --sign - --preserve-metadata=entitlements,flags "$PLAYER/mpv.app"
fi

# libmpv for video inside the app window. mpv.app links it statically and
# the mpv project ships no macOS libmpv, so take Homebrew's (prebuilt for
# this macOS and processor) and copy in the libraries it needs, relinked to
# load from next to it. Not pinned like the rest: Homebrew has one version.
BREW="$(brew --prefix)"
[ -f "$BREW/lib/libmpv.2.dylib" ] || brew install mpv

# bundle_dylibs <folder>: copy every non-system library the libraries in
# <folder> need into it, under the name they ask for (Homebrew libraries ask
# for each other as @rpath/libx.1.dylib, absolute paths or @loader_path),
# and relink them all to @loader_path. Repeats until nothing new is copied.
# (No arrays: macOS's bash 3.2 rejects empty ones under set -u.)
bundle_dylibs() {
  local dir="$1" more=1 f dep name src own rp
  while [ "$more" = 1 ]; do
    more=0
    for f in "$dir"/*.dylib; do
      [ -e "$dir/.done-$(basename "$f")" ] && continue
      own="$(otool -D "$f" | sed -n 2p)"
      for dep in $(otool -L "$f" | tail -n +2 | awk '{print $1}'); do
        case "$dep" in /usr/lib/* | /System/*) continue ;; esac
        [ "$dep" = "$own" ] && continue
        name="$(basename "$dep")"
        if [ ! -f "$dir/$name" ]; then
          case "$dep" in
            /*) src="$dep" ;;
            *) src="$( (ls "$BREW/lib/$name" "$BREW"/opt/*/lib/"$name" 2>/dev/null || true) | head -n 1)" ;;
          esac
          if [ -z "$src" ] || [ ! -f "$src" ]; then
            echo "cannot find $dep (needed by $f)" >&2
            exit 1
          fi
          cp -L "$src" "$dir/$name"
          chmod u+w "$dir/$name"
          install_name_tool -id "@loader_path/$name" "$dir/$name" 2>/dev/null
          more=1
        fi
        install_name_tool -change "$dep" "@loader_path/$name" "$f" 2>/dev/null
      done
      # Homebrew's search paths would only find the build machine's copies.
      for rp in $(otool -l "$f" | awk '$1 == "cmd" && $2 == "LC_RPATH" { getline; getline; print $2 }'); do
        install_name_tool -delete_rpath "$rp" "$f" 2>/dev/null
      done
      touch "$dir/.done-$(basename "$f")"
    done
  done
  rm -f "$dir"/.done-*
}
mkdir -p "$PLAYER/lib"
cp -L "$BREW/lib/libmpv.2.dylib" "$PLAYER/lib/libmpv.2.dylib"
chmod u+w "$PLAYER/lib/libmpv.2.dylib"
install_name_tool -id @loader_path/libmpv.2.dylib "$PLAYER/lib/libmpv.2.dylib" 2>/dev/null
bundle_dylibs "$PLAYER/lib"
codesign --force --sign - "$PLAYER/lib/"*.dylib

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
# libmpv loads from the app (dlopen's own error if not).
python3 -c 'import ctypes, sys; ctypes.CDLL(sys.argv[1]); print("libmpv loads")' "$PLAYER/lib/libmpv.2.dylib"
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
