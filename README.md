# JellyRust

Jellyfin client built with Tauri 2 (Rust) + Svelte 5, with playback in a bundled mpv. See [plan.md](plan.md).

With a [Seerr](https://github.com/seerr-team/seerr) server, users can also find titles the library doesn't have and request them, signed in with their Jellyfin account. It's found at `requests.<domain>` of an `https` Jellyfin address, or set in Settings → Requests. Jellyfin administrators can connect Radarr, Sonarr and Bazarr for release search, downloads and subtitles.

## Layout

| Path | What |
|---|---|
| `src/` | Svelte front end (talks only to Tauri commands) |
| `src-tauri/src/` | Rust backend: `jellyfin`, `seerr`, `player`, `config`, `secrets`, `platform`, `images` |
| `packaging/linux/` | Flatpak manifest (bundles mpv, libplacebo, ffmpeg, uosc, yt-dlp + deno for trailers) |
| `packaging/macos/` | macOS app and disk image (bundles mpv, uosc, yt-dlp, deno, ffmpeg) |
| `packaging/windows/` | Windows installer (bundles mpv, libmpv, uosc, yt-dlp, deno, ffmpeg) |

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

## Build the macOS app

```sh
packaging/macos/build.sh    # on a Mac: writes jellyrust-X.Y.Z-<aarch64|x86_64>.dmg
```

Needs the Xcode command line tools, Rust, Node and pnpm. It builds for the Mac it runs on (macOS 15 or later), downloads the pinned player tools and compiles FreeType and a small ffmpeg (cached in `packaging/macos/.cache/`). CI builds the Apple Silicon image on every pull request, downloadable from the run's artifacts; releases don't include an Intel one yet.

The app is ad-hoc signed, not notarized, so macOS blocks a downloaded copy the first time: open it once, then allow it in System Settings → Privacy & Security → Open Anyway (or run `xattr -dr com.apple.quarantine /Applications/JellyRust.app`). After an update, Keychain may ask again for access to the saved sign-in.

## Settings

Settings live in `~/.config/jellyrust/` (macOS: `~/Library/Application Support/jellyrust/`, Windows: `%APPDATA%\jellyrust\`), outside the app, so the Flatpak and dev builds share them and removing the app or its data keeps them. `config.json.bak` is the last good save and is used if `config.json` is lost or damaged. On first launch, settings from the older per-app folder are copied over.

## Error reports

Warnings, errors and panics from the backend, failed commands and uncaught errors from the interface are sent to the maintainer's [Sentry](https://sentry.io) project.

The DSN isn't in the repository. A build takes it from `JELLYRUST_SENTRY_DSN` or from a `.sentry-dsn` file at the root (ignored by git), and release builds get it from the `SENTRY_DSN` repository secret. Without one, as in forks and pull request builds, nothing is sent.

Reports are on by default and can be turned off in Settings → About. Server addresses, keys, emails, file paths and quoted titles are removed first. Reports wait on disk until they can be sent, and the same error is sent at most once an hour.

A crash in native code (libmpv, the graphics driver) is only reported as "didn't exit cleanly" at the next start, without a stack trace.

## Where things live (Flatpak)

- Image cache: `~/.var/app/fr.akelio.JellyRust/cache/fr.akelio.JellyRust/images/`
- Trailer cache (capped at 2 GB): `~/.var/app/fr.akelio.JellyRust/cache/fr.akelio.JellyRust/trailers/`
- Jellyfin token: system keyring (Secret Service), never on disk in plain text
- Your own mpv overrides: `~/.var/app/fr.akelio.JellyRust/config/mpv/`

On macOS the caches are in `~/Library/Caches/fr.akelio.JellyRust/`, the token is in the Keychain, and your mpv overrides go in `~/Library/Application Support/jellyrust/mpv/mpv.conf`.

## Releases and updates

Each release has its own branch, named after it:

```sh
git switch -c vX.Y.Z
packaging/release.sh X.Y.Z   # bump versions and commit
git push -u origin vX.Y.Z    # then open a pull request into main and merge it
git fetch && git tag -a vX.Y.Z -m "JellyRust X.Y.Z" origin/main && git push origin refs/tags/vX.Y.Z
```

The tag makes CI build the Flatpak, the macOS image and the Windows installer, and publish the GitHub release. CI otherwise runs only for pull requests and manual starts (`gh workflow run ci.yml --ref <branch>`).

Installed apps check the latest GitHub release shortly after startup (and from Settings → About). Accepting downloads the release's `.flatpak` and opens it in the system installer (KDE Discover / GNOME Software); restart JellyRust afterwards. On Apple Silicon Macs it downloads and opens the release's `.dmg`. Manual install: `flatpak install --user jellyrust-X.Y.Z-x86_64.flatpak`, or drag the app from the `.dmg` into Applications. The check needs the repository to be public. On Windows it downloads and runs the release's `-setup.exe`.
