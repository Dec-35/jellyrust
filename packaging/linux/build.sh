#!/usr/bin/env bash
# Build and install the Flatpak for the current user.
#   packaging/linux/build.sh            build + install
#   packaging/linux/build.sh --bundle   also export jellyrust.flatpak
#
# Builder state lives outside $HOME by default: home directories with default
# ACLs (e.g. for clamscan) make flatpak-builder's `cp -a` fail with EINVAL.
set -euo pipefail
cd "$(dirname "$0")"

STATE="${JELLYRUST_FLATPAK_STATE:-/var/tmp/jellyrust-flatpak}"
mkdir -p "$STATE"
# Persistent cargo/pnpm caches for the app module (see build-app.sh).
mkdir -p /var/tmp/jellyrust-flatpak/cache

flatpak run --user --filesystem="$STATE" org.flatpak.Builder \
  --user --install --force-clean --ccache \
  --install-deps-from=flathub \
  --state-dir="$STATE/state" \
  --repo="$STATE/repo" \
  "$STATE/build-dir" fr.akelio.JellyRust.yml

if [[ "${1:-}" == "--bundle" ]]; then
  flatpak build-bundle "$STATE/repo" ../../jellyrust.flatpak fr.akelio.JellyRust \
    --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo
  echo "Bundle: $(realpath ../../jellyrust.flatpak)"
fi
