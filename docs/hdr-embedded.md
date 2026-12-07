# HDR support in the embedded player (Linux)

This document explains why **HDR playback cannot be rendered inside the custom
player on Linux with the current GTK3 + GLArea implementation** and lists the
available work‑arounds.

## Why it doesn’t work right now

1. **GTK compositor limitation** – The embedded player uses a `gtk::GLArea`
   that renders an 8‑bit RGB framebuffer. GTK’s compositing pipeline (both X11
   and Wayland) only knows how to composite 8‑bit sRGB surfaces; the high‑
   dynamic range data is discarded before it reaches the screen.

2. **Libmpv rendering path** – In `src-tauri/src/player/embed.rs` the
   `Render::new()` helper creates an OpenGL/EGL surface for the GLArea.  The
   EGL configuration used cannot request a 10/12‑bit HDR color space; libmpv
   therefore renders in SDR.

3. **Wayland/X11 fallback** – When `embedded` is disabled, the app spawns an
   external mpv window which bypasses GTK entirely.  In that case libmpv can
   use its own Vulkan or OpenGL rendering and a compositor that supports HDR
   (e.g., GNOME Shell 40+, KDE Plasma 6) will correctly display the stream.

Because of these two constraints, the embedded player is limited to SDR only.

## Current options for HDR playback

| Option | How to use it | Pros / Cons |
|--------|---------------|-------------|
| **External window** | Leave "Play inside the app window" disabled in Settings → Playback. | Full HDR support, but loses the seamless UI integration. |
| **Conditional external window for HDR** | Programmatically detect an HDR stream and set `embedded: false` when it is detected. | Keeps the UI in‑app for SDR content, opens a second window only for HDR. |
| **Future work – Vulkan or native windows** | Re‑build libmpv with `--enable-vulkan` and expose a native Wayland/X11 surface that can be an HDR10 framebuffer; update `embed.rs` to use it instead of the GLArea. | Requires significant change in Rust/GTK code, not available today. |

## Recommendation for now

Use the external mpv window for any content that contains HDR metadata.  For all
other playback, keep "Play inside the app window" enabled to enjoy the custom
player with overlay controls.

If you need a proof‑of‑concept or wish to experiment with Vulkan rendering,
feel free to fork this repository and adjust `src-tauri/src/player/embed.rs`
accordingly.  The existing code paths for external mpv playback can serve as
reference.
