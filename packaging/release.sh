#!/usr/bin/env bash
# Bump the app version everywhere, commit and tag. Then publish with:
#   git push --follow-tags
# CI builds the Flatpak and the macOS disk images for the tag and attaches
# them to a GitHub release, which installed apps offer as an update.
set -euo pipefail
cd "$(dirname "$0")/.."

v="${1:-}"
[[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "usage: $0 X.Y.Z" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "commit your changes first" >&2; exit 1; }
git rev-parse "v$v" >/dev/null 2>&1 && { echo "tag v$v already exists" >&2; exit 1; }

sed -i "0,/^version = \".*\"/s//version = \"$v\"/" src-tauri/Cargo.toml
sed -i "0,/\"version\": \".*\"/s//\"version\": \"$v\"/" src-tauri/tauri.conf.json package.json
# Newest release first in the AppStream metadata.
sed -i "s|  <releases>|  <releases>\n    <release version=\"$v\" date=\"$(date +%F)\"/>|" packaging/linux/fr.akelio.JellyRust.metainfo.xml
cargo update --manifest-path src-tauri/Cargo.toml -p jellyrust --offline >/dev/null 2>&1 || true

git add -A
git commit -m "chore: release v$v"
git tag -a "v$v" -m "JellyRust $v"
echo "Tagged v$v. Publish with: git push --follow-tags"
