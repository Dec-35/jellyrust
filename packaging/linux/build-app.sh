#!/usr/bin/env bash
# Builds the app inside flatpak-builder (called from the manifest).
# With the cache dir from build.sh present (local builds), cargo and pnpm
# reuse earlier work so only changed code recompiles, and the release
# profile skips the slow whole-program LTO. CI keeps the full profile.
set -euo pipefail

CACHE=/var/tmp/jellyrust-flatpak/cache
if [ -d "$CACHE" ] && [ -w "$CACHE" ]; then
  echo "build-app: using local caches in $CACHE"
  export CARGO_HOME="$CACHE/cargo-home"
  export CARGO_TARGET_DIR="$CACHE/cargo-target"
  export npm_config_store_dir="$CACHE/pnpm-store"
  export CARGO_PROFILE_RELEASE_LTO=false
  export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
  export CARGO_PROFILE_RELEASE_INCREMENTAL=true
fi

pnpm install --frozen-lockfile
pnpm tauri build --no-bundle

mkdir -p target
cp "${CARGO_TARGET_DIR:-src-tauri/target}/release/jellyrust" target/jellyrust
