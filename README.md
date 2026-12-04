# JellyRust

Jellyfin client built with Tauri 2 (Rust) + Svelte 5, with playback in a bundled mpv. See [plan.md](plan.md).

## Layout

| Path | What |
|---|---|
| `src/` | Svelte front end (talks only to Tauri commands) |
| `src-tauri/src/` | Rust backend: `jellyfin`, `player`, `config`, `secrets`, `platform`, `images` |
| `packaging/linux/` | Flatpak manifest (bundles mpv, libplacebo, ffmpeg, uosc, yt-dlp + deno for trailers) |
| `packaging/windows/` | Windows packaging (post-POC) |

## Develop (host, fast UI iteration)

```sh
packaging/linux/dev.sh  # UI hot reload + incremental Rust; mpv/yt-dlp from the installed Flatpak
cargo test --manifest-path src-tauri/Cargo.toml
pnpm check
```

Host builds need `webkit2gtk4.1-devel` (Fedora). On Bazzite, do this inside a toolbox.

## Build the Flatpak (source of truth)

```sh
packaging/linux/build.sh            # build + install for the current user
packaging/linux/build.sh --bundle   # also write jellyrust.flatpak
flatpak run fr.akelio.JellyRust
```

Needs `org.flatpak.Builder` from Flathub. The first build compiles ffmpeg, libplacebo and mpv, so it's slow. After that only the app module rebuilds, and it keeps cargo/pnpm caches in `/var/tmp/jellyrust-flatpak/cache` and skips whole-program LTO, so only changed code recompiles (CI builds from scratch with full LTO). Later builds are cached in `/var/tmp/jellyrust-flatpak/` (outside `$HOME`, whose default ACLs break flatpak-builder; override with `JELLYRUST_FLATPAK_STATE`).

To install on another machine (e.g. Bazzite): `flatpak install --user jellyrust.flatpak`.

## Where things live (Flatpak)

- Config: `~/.var/app/fr.akelio.JellyRust/config/fr.akelio.JellyRust/config.json`
- Image cache: `~/.var/app/fr.akelio.JellyRust/cache/fr.akelio.JellyRust/images/`
- Trailer cache (capped at 2 GB): `~/.var/app/fr.akelio.JellyRust/cache/fr.akelio.JellyRust/trailers/`
- Jellyfin token: system keyring (Secret Service), never on disk in plain text
- Your own mpv overrides: `~/.var/app/fr.akelio.JellyRust/config/mpv/`
