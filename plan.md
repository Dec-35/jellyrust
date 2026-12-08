# Plan: JellyRust — Custom Jellyfin Client (Tauri + mpv)

**Current focus:** a Fedora proof of concept, shipped as a Flatpak that runs unchanged on immutable distros like Bazzite. The code stays cross-platform, but Windows work is deferred until the POC is done.

**v1** is a usable daily driver, with an external mpv window for playback. **v2** is the polish and integration phase, with embedded playback.

## Status (2026-12-03)

- **Phase 0 — done.** Flatpak with bundled mpv builds and runs; CI workflow added.
- **Phase 1 — mostly done.** Home (hero + Next Up + Recently Added), library grids, detail/series pages, search, image cache, keyboard/gamepad focus, TV mode, context menus, background trailers on detail pages (YouTube links from Jellyfin, fetched with bundled yt-dlp + deno, cached, 15% volume). Left: a truly virtualized grid, gamepad testing in the sandbox.
- **Phase 2 — mostly done.** mpv playback with uosc, Jellyfin progress reporting and resume, audio/subtitle choice, autoplay with a Netflix-style "Next Episode" button at the credits, "Skip Intro" (both from Jellyfin segments or chapters, with heuristics for unnamed chapters), clear errors for unreadable files. Left: **HDR verification**, clickable overlay buttons.
- **Phase 3 — done (to test).** Settings → Subtitles: size, text colour, outline size/colour, background box + opacity, vertical position, ASS "keep their style / use mine". Saved per Jellyfin user, applied live over IPC, with a preview. Delay saved per title (series for episodes), adjustable from the app or with mpv's `z`/`x`; image subtitles flagged as size/position only.
- **Phase 4 — built, to test.** TMDB recommendations and search, TMDB detail page with Add / Interactive search via Radarr and Sonarr, download status, disk usage.
- **v2 — in progress (branch `v2`).** Built, to test: Bazarr subtitles; design system (`docs/design-system.html`) applied app-wide; Downloads page + arrival notifications; instant start from saved home data; thumbs up/down.
- **v2.2.2 — validated (branch `v2.2.2`).** Embedded mpv (Linux), our own player controls, TMDB episode stills, trailers on the home hero.
- **v2.3.0 — released 2026-12-07 (from branch `v2.2.3`).** The Windows build (NSIS installer from CI, bundled player stack) and the embedded player on every OS: Windows and macOS pass CI (installer, disk image, embedded video tests); still to try on real Windows and Mac hardware.

## Stack and architecture

- **Shell:** Tauri 2. It is not Electron: it uses the system webview (WebKitGTK on Linux, WebView2 on Windows) and ships no bundled Chromium or Node. Binaries are a few MB and use far less memory.
- **Front end:** Svelte 5 + TypeScript + Vite, with no UI framework. Svelte compiles to plain DOM updates with no virtual DOM and a very small runtime, which makes it the lightest practical option for a UI this size. Use plain CSS with design tokens (custom properties) instead of Tailwind or a component library.
- **Backend services:** Jellyfin (library, auth, watch state), TMDB (free API: search, details, recommendations), and Radarr/Sonarr (adding titles, interactive release search, download status). Nothing extra runs server-side.
- **Player:** an external mpv process controlled over JSON IPC (v1), with the mpv render API embedded in the window as the v2 goal.
- **Rust modules:** `jellyfin` (API client), `tmdb` (search, details, recommendations), `discover` (recommendations + Radarr/Sonarr commands), `arr` (Radarr/Sonarr client), `player` (mpv control, behind a trait), `config` (settings and per-title state), `secrets` (keyring access), `platform` (OS-specific paths and binaries, split with `cfg`).
- **Rule:** the front end never talks to services directly. It calls Tauri commands, so API keys and tokens stay on the Rust side.

**App ID:** `fr.akelio.JellyRust`
**Test server:** `https://movies.m-legal.fr` (credentials are entered in the app at runtime and are never committed).

## Repository layout

```
jellyrust/
├── src/                     # Svelte front end (shared, platform-agnostic)
├── src-tauri/               # Rust backend (shared; OS differences behind cfg in platform/)
│   └── src/{jellyfin,recs,requests,player,config,secrets,platform}/
├── packaging/
│   ├── linux/               # Flatpak: manifest, mpv/libplacebo modules, desktop file, metainfo, icons
│   └── windows/             # Placeholder for now: MSI/NSIS config and bundled mpv (post-POC)
└── plan.md
```

Shared code lives in `src/` and `src-tauri/`. Only packaging and the small `platform` module differ by OS.

## Linux/Bazzite constraints (these apply from day 1)

Bazzite and other Fedora Atomic variants are immutable: you can't `dnf install` dependencies, and an RPM would require rpm-ostree layering. The app must therefore be fully self-contained.

- **Flatpak is the Linux delivery format, starting in Phase 0, not v2.** Every feature is tested inside the sandbox. `cargo tauri dev` on the host is only for fast UI iteration.
- **Runtime:** `org.gnome.Platform`/`org.gnome.Sdk` (it provides WebKitGTK 4.1, which Tauri needs). Rust and Node come from the `org.freedesktop.Sdk.Extension.rust-stable` and `node` extensions. Builds stay offline-reproducible with `flatpak-cargo-generator` and `flatpak-node-generator`.
- **mpv is bundled, never taken from the host.** The manifest builds mpv, libplacebo and their dependencies (ffmpeg comes from the runtime's codecs extension, or is built as a module if direct play needs more), plus the uosc or ModernZ script and a default `mpv.conf`. The `player` module finds mpv through `platform`: `/app/bin/mpv` in the Flatpak, and a configurable path or `PATH` elsewhere.
- **Sandbox permissions (minimal):** `--socket=wayland`, `--socket=fallback-x11`, `--device=dri`, `--share=network`, `--socket=pulseaudio` (PipeWire-compatible), `--talk-name=org.freedesktop.secrets`. Don't grant any filesystem access unless a later feature needs it.
- **mpv IPC socket:** `$XDG_RUNTIME_DIR/app/fr.akelio.JellyRust/mpv-<pid>.sock`, which is private to the sandbox and cleaned up on exit.
- **Secrets:** the Jellyfin token and the TMDB and Radarr/Sonarr API keys go in the system keyring (Secret Service through the `keyring` crate), never in plaintext config. Config lives in `$XDG_CONFIG_HOME`, which Flatpak redirects into `~/.var/app/...`.
- **HDR:** mpv runs with `--vo=gpu-next --gpu-api=vulkan` on native Wayland and uses the color-management protocol. Target KDE Plasma 6, which is both the dev machine and Bazzite's KDE edition. The WebKit UI can't render HDR, which is another reason playback stays in a separate mpv window in v1.
- **Gamepad/couch use:** Bazzite is often used on a TV or a Steam Deck, so the focus system and controller navigation from Phase 1 are first-class. Add a fullscreen "TV mode" launch flag that is usable from Steam Big Picture.
- **Dev environment:** host tools (Rust, Node, pnpm) or a toolbox container for UI work, and `flatpak-builder` (installed as a Flatpak, at user scope) for real builds. Nothing on the host is required at runtime.

## v1: Daily driver (Fedora/Bazzite POC)

**Phase 0: Setup (about 1 weekend)**
- Scaffold Tauri 2 + Svelte 5 + TS, using the repo layout above.
- Write the Flatpak manifest in `packaging/linux/` with mpv bundled, and get a "hello window" running with `flatpak run fr.akelio.JellyRust` that can launch the bundled `mpv --version`.
- Write the Rust Jellyfin client: login, libraries, items, images, continue watching, next up. Test against `movies.m-legal.fr`, and store the token in the keyring.
- Set up CI that builds the Flatpak bundle (`.flatpak`) on each push.

**Phase 1: Browse UI (1–2 weekends)**
- Home page with rows: Continue Watching, Next Up, Recently Added, and "Because you watched X" (TMDB, Phase 4).
- Hero banner, poster cards with hover or focus states, a detail page (cast, seasons, episodes, tracks), and search.
- Image caching (on disk in `$XDG_CACHE_HOME`, served to the webview through a custom Tauri URI scheme) and virtualized lists. Do this early, because it's what makes the app feel fast.
- Keyboard and gamepad navigation with a proper focus system, plus the TV mode.

**Phase 2: Playback (2–3 weekends)**
- Launch the bundled mpv as a separate window with `gpu-next`, using the Jellyfin direct-play URL, and control it over IPC.
- Use the bundled uosc or ModernZ for on-screen controls.
- Report progress back to Jellyfin: start, progress ticks and stop. This is what feeds your watch history and so your recommendations.
- Audio and subtitle track selection, resume position, and autoplay of the next episode.
- Test HDR10 inside the Flatpak on KDE Plasma 6, on this machine and on a Bazzite install (a VM or real hardware). Expect to spend real debugging time here.

**Phase 3: Subtitles panel (1 weekend)**
- Settings UI for size, color, background box, outline, vertical position and delay. These map to `sub-scale`, `sub-color`, `sub-back-color`, `sub-border-style`, `sub-pos` and `sub-delay`.
- Live-apply over IPC, and save per user. Save the delay per title.
- Handle the limits: ASS override mode, and image subs (PGS) that can only be scaled and moved.

**Phase 4: Discover and download (1–2 weekends)**
No Streamystats or Seerr: TMDB (free key) plus Radarr/Sonarr's own APIs.
- Recommendations: seeds are the user's recently watched and favourite titles (their TMDB ids come from Jellyfin). TMDB's `/{movie|tv}/{id}/recommendations` for each seed are blended (shared and high-ranked first), minus what the library has. Home shows "Recommended for you" and "Because you watched X" rows, cached for a few hours.
- Search also queries TMDB and shows titles the library doesn't have, greyed out with a "Missing" tag.
- A TMDB detail page (backdrop, trailer, cast, more like this) is the only place to download. Split button: **Add to Radarr/Sonarr** (adds with the default quality profile and root folder, then searches automatically) and **Interactive search** (a popup listing the indexers' releases with quality, size, age, peers, custom-format score and rejections; pick one to send to the download client). Sonarr is addressed by TVDB id (from TMDB's external ids) and searches one season at a time.
- Status on the button: in Radarr/Sonarr, downloading (progress from the queue), downloaded. Once Jellyfin has the title, its own page replaces the TMDB one.
- Settings: TMDB key; Radarr/Sonarr URL + key (checked against `system/status`, kept in the keyring) and default profile/folder. The account popup shows library disk usage from Radarr/Sonarr.

**POC done when:** the Flatpak installs and runs on stock Bazzite with no host changes, and you can browse, play 4K HDR, tune subtitles, and request a missing title from a recommendation without leaving the app.

**Phase 5: Windows port (after the POC)**
- Fill in `packaging/windows/`: bundle `mpv.exe` and libmpv, a WebView2 bootstrapper, and an MSI/NSIS installer.
- Implement the Windows side of `platform` (named-pipe IPC for mpv, Credential Manager through `keyring`).
- Test HDR10 on Windows.

## v2: Polish and integration

- **Embedded mpv (v2.2.2, Linux built).** At startup the webview is moved into a `gtk::Overlay` above a `gtk::GLArea` and made transparent (the layering miteiru and stremio-accru use). Playing, libmpv (loaded at runtime, `player/libmpv.rs`) draws into the GLArea with the render API: GL functions through EGL on Wayland or GLX on X11, the Wayland/X11 display passed for VA-API interop (wiring after mpv-examples' GTK sample). The page goes see-through and draws **our own player controls** (`PlayerOverlay.svelte`, Netflix/YouTube-style: Back + title, seek bar with buffered range, chapter ticks and hover time, play/pause, ±10 s, next episode, volume, time, episodes menu (seasons → episodes, prefetched in the background as soon as an episode starts), subtitle and audio menus, settings menu with **quality presets** (Original = direct play; 1080p 20/8 Mbps, 720p 4 Mbps, 480p 1.5 Mbps = Jellyfin HLS transcode to H.264/AAC, text subtitles as separate files, an image subtitle burned in; the choice is remembered and switching restarts at the same position with the same tracks), full screen; auto-hide after 3 s; click = pause, double click = full screen). uosc isn't loaded in this mode. mpv streams the properties the controls need as `player-state` events; Skip intro / Next episode become HTML buttons (`player-button`). Keys still go to mpv, so its shortcuts work; the gamepad drives it too. If embedding fails, playback falls back to mpv's window. Settings → Playback → "Play inside the app window" (default on). **HDR on Linux (v2.4.0):** where the compositor has `wp_color_management_v1` (KDE Plasma 6, GNOME 48+), the video goes into our own Wayland subsurface below the (now see-through, `tauri.linux.conf.json`) window instead of the GLArea: 10-bit EGL, described BT.2100 PQ for HDR video when the compositor's preferred description for it is HDR (`embed_wayland.rs`). X11 and other compositors keep the GLArea (SDR, tone-mapped). `JELLYRUST_VIDEO_SUBSURFACE=0` forces the GLArea, `JELLYRUST_HDR=force` sends PQ even to an SDR screen (testing). Plan in `docs/hdr-plan.md`. The controls show an HDR badge (Dolby Vision, HDR10, HLG). **Windows (v2.2.3):** a child window at the bottom of the app window's z-order is mpv's `wid` (mpv draws there itself with gpu-next/D3D11, a 10-bit flip-model swap chain since v2.4.0 so HDR stays HDR when Windows HDR is on; its window is disabled so input reaches the page), and WebView2 is transparent (`tauri.windows.conf.json`). **macOS (v2.2.3):** an NSView under the WKWebView, hosting a CAOpenGLLayer the render API draws into (v2.4.0; half-float, and tagged BT.2100 PQ with EDR for HDR video on an EDR screen; mpv's own `wid` embedding shows black under a web view), and the web view stops drawing its background. The app bundles Homebrew's libmpv with the libraries it needs, relinked to load from next to it (`bundle_dylibs` in `packaging/macos/build.sh`), since the mpv project ships no macOS libmpv. Left: test on AMD/Intel/NVIDIA (NVIDIA may need `WEBKIT_DISABLE_DMABUF_RENDERER=1`), test on Windows and macOS hardware, subtitle delay and style from the controls.
- **Better recommendations (thumbs built).** Thumbs up/down on detail pages; right-click on TMDB cards → More like this / Not interested. Liked titles always seed recommendations ("Because you liked…" rows); not-interested titles never seed and are filtered from recommendations, Popular, More like this and search, immediately in the UI. Stored per user. Left: implicit signals (rewatches, abandonment).
- **Subtitle extras (Bazarr: built).** Settings → Bazarr (URL + key). Movie pages, and each episode card on a show page, get a Subtitles dialog: present and missing languages from Bazarr's profile, one-click automatic search per missing language, and a provider search to pick a file. Jellyfin rescans the item afterwards (admin accounts; otherwise at the next library scan). Ids are mapped through Radarr/Sonarr. Left: per-show subtitle profiles.
- **Skip intro and credits:** use Jellyfin's chapter or segment data.
- **Fast startup (built).** The last home rows, library tabs, recommendations and trending lists are saved per user (JSON in the cache dir, cleared on sign-out). The home page paints from them at once and swaps in fresh data; if the server is unreachable, the saved rows stay with a notice. Posters are already on disk (image cache). SQLite turned out unnecessary for this.
- **Downloads (built).** Header button with the number in progress. The page lists Radarr + Sonarr's queues (season packs grouped; progress, time left, import warnings; remove, or remove-and-find-another), titles requested from the app that are still searching (search again), and those that arrived in the last two weeks. Requests are kept per user; a watcher checks the library every 90 s and sends a desktop notification when one arrives.
- **Quality of life:** multiple profiles, a "new episodes" notification.
- **Distribution:** publish to a personal Flatpak repo, or to Flathub, so updates come from `flatpak update` (which also handles auto-update on Bazzite). Windows gets the Tauri updater.

## Risks and how to handle them

| Risk | Mitigation |
|---|---|
| HDR on Linux depends on the compositor and driver | Test on KDE Plasma 6 inside the Flatpak early. Keep the external mpv window as a fallback. |
| Bundled mpv/ffmpeg in Flatpak lacks codecs or is slow to build | Use the runtime's ffmpeg-full extension where possible, cache the builder state in CI, and pin module versions. |
| Something works on the host but breaks in the sandbox | Treat `flatpak run` as the source of truth from Phase 0. CI builds the bundle on every push. |
| WebKitGTK is slower than Chromium for heavy UIs | Keep the DOM small (virtualized lists), avoid heavy CSS effects, and cache images on disk. |
| Embedded mpv with an overlay UI is brittle | Delay it to v2. Keep the player behind a trait so you can swap implementations. |
| Vibe-coded UI gets messy | Define design tokens and a small component set first. Keep the Rust API contract stable and typed, and write a few tests for the API clients. |
| TMDB recommendations are generic ("people also liked") | Blend several seeds; later add own signals and thumbs up/down. |
| Direct play fails for some codecs or containers | Rely on mpv for local playback and avoid server-side transcoding. |

## Suggested first week

1. Scaffold Tauri + Svelte, and get the Flatpak building and running with bundled mpv.
2. Build the Jellyfin login (against `movies.m-legal.fr`, with the token in the keyring) and a library grid.
3. Play one file in the bundled mpv with HDR on KDE Plasma 6. This de-risks the hardest part first.
4. Add TMDB recommendation rows to the home page.
