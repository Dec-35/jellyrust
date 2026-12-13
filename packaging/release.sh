#!/usr/bin/env bash
# Bump the app version everywhere and commit, on the version's own branch
# (vX.Y.Z). Releasing is then: push the branch, merge a pull request into
# main, tag main. CI builds the Flatpak, the macOS disk image and the Windows
# installer for the tag and attaches them to a GitHub release, which installed
# apps offer as an update.
set -euo pipefail
cd "$(dirname "$0")/.."

v="${1:-}"
[[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "usage: $0 X.Y.Z" >&2; exit 1; }
[ "$(git branch --show-current)" = "v$v" ] || { echo "switch to branch v$v first" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "commit your changes first" >&2; exit 1; }
git rev-parse -q --verify "refs/tags/v$v" >/dev/null && { echo "tag v$v already exists" >&2; exit 1; }

sed -i "0,/^version = \".*\"/s//version = \"$v\"/" src-tauri/Cargo.toml
sed -i "0,/\"version\": \".*\"/s//\"version\": \"$v\"/" src-tauri/tauri.conf.json package.json
# Newest release first in the AppStream metadata.
sed -i "s|  <releases>|  <releases>\n    <release version=\"$v\" date=\"$(date +%F)\"/>|" packaging/linux/fr.akelio.JellyRust.metainfo.xml
cargo update --manifest-path src-tauri/Cargo.toml -p jellyrust --offline >/dev/null 2>&1 || true

git add -A
git commit -m "chore: release v$v"
echo "Now push v$v and open a pull request into main. Once it's merged:"
echo "  git fetch && git tag -a v$v -m 'JellyRust $v' origin/main && git push origin refs/tags/v$v"
