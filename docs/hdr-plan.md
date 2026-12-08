# HDR in the in-app player

Goal: HDR video plays as HDR inside the app window on Linux, macOS and
Windows, so the standalone mpv window can go away.

## Where things stand (v2.3.0)

| OS | How the in-app player draws | HDR today |
|----|-----------------------------|-----------|
| Linux | libmpv render API (OpenGL) into a `gtk::GLArea` under the webview | Tone-mapped to SDR. GTK3 composites 8-bit sRGB and has no colour management, so it cannot hand an HDR surface to the compositor. |
| Windows | mpv owns a child HWND under the transparent WebView2 (`wid`, `vo=gpu-next`, `gpu-api=d3d11`, `d3d11-flip=no`) | Tone-mapped to SDR. HDR10 output needs a flip-model swapchain, which `d3d11-flip=no` turns off. |
| macOS | libmpv render API (OpenGL 3.2 core) into an NSView under the WKWebView | Tone-mapped to SDR. The GL surface is 8-bit and not EDR. |

The standalone window (`embedded = false`) already renders HDR where the
system can: the bundled `mpv.conf` sets `vo=gpu-next`, `gpu-api=vulkan` and
`target-colorspace-hint=yes`.

### Notes on the earlier analysis (`docs/hdr-embedded.md`, branch `fix/remember-audio-language`)

- Right: the Linux in-app player is SDR-only because of GTK3.
- Not quite: the `GLArea` creates the GL context, not our `Render`; the limit
  is GTK3's compositing, not an EGL config we choose. HDR is tone-mapped to
  SDR, not dropped.
- Wrong: GNOME renders HDR from GNOME 48, not 40.
- Wrong: libmpv is already built with Vulkan (`-Dvulkan=enabled`, mpv 0.42).
  It would not help anyway: the render API only offers OpenGL and software,
  and mpv cannot be given a foreign Wayland surface (`wid` is X11, Windows
  and macOS only).
- Missing: Windows and macOS.

Upgrading the Flatpak runtime does not help: it is already GNOME 51 with
mpv 0.42. GTK4 would, but Tauri/wry is GTK3-only. What matters on Linux is
the user's compositor (`wp_color_management_v1`).

## Plan (v2.4.0, one commit per step)

### 1. Detection, everywhere

- Read `video-params/gamma` (`pq`, `hlg`) and `video-params/primaries` from
  mpv; tell the overlay the video is HDR and show an "HDR" badge.
- Keep today's SDR tone mapping wherever the display or the system can't do
  HDR: no regression.

### 2. Windows

- `d3d11-flip=yes`, `d3d11-output-format=rgb10_a2`, `d3d11-output-csp=auto`,
  `target-colorspace-hint=yes`.
- Risk: a flip-model swapchain in the child window must still composite under
  the transparent WebView2. Test on a real machine.
- Plan B: a borderless top-level mpv window kept behind the app window.

### 3. macOS

- NSView `wantsExtendedDynamicRangeOpenGLSurface = YES`, a float pixel format
  (`NSOpenGLPFAColorFloat`, 64-bit colour), an RGBA16F target and an extended
  linear sRGB colour space.
- mpv renders extended linear sRGB; `target-peak` comes from
  `NSScreen.maximumExtendedDynamicRangeColorComponentValue`, followed when it
  changes (brightness, other screen).
- Fallback: CAMetalLayer with mpv Vulkan through MoltenVK.

### 4. Linux (Wayland)

- Our own `wl_subsurface` below the GTK window's surface, with a 10-bit
  (RGBA1010102) or fp16 EGL window.
- `wp_color_management_v1` on that subsurface: PQ / BT.2020 and the video's
  mastering metadata.
- libmpv render API on that EGL surface, `target-trc=pq`,
  `target-prim=bt.2020`, `target-peak` from the compositor's preferred image
  description.
- The GTK window is transparent over the video; the compositor blends the SDR
  UI over the HDR video.
- Needs KDE Plasma 6 or GNOME 48+. X11 keeps the `GLArea` path.

### 5. Retire the standalone window

- Only once 2–4 work on real machines. Until then the setting stays, and HDR
  falls back to the standalone window where the in-app player can't do it.

## Status

Steps 1–4 are in v2.4.0 and build on every OS. Seen working: Linux on KDE
Plasma 6.8 with an SDR screen (10-bit subsurface; HDR video tone-mapped by
mpv, and with `JELLYRUST_HDR=force` described PQ and tone-mapped by KWin, both
looking the same). Not yet seen on an HDR screen, nor on Windows or macOS.
Switches for testing:

- Linux: `JELLYRUST_VIDEO_SUBSURFACE=0` goes back to the GLArea;
  `JELLYRUST_HDR=force` describes HDR video as PQ even on an SDR screen (the
  compositor tone-maps).
- Windows: flip model is the default. mpv draws into its own top-level window under the (transparent) app window: a child window never showed through WebView2, whatever the swap chain. `JELLYRUST_D3D11_FLIP=no` goes back to bit-block transfer (SDR, colorspace hint off).

The app logs its choices on stderr: `[embed] video subsurface, 10 bits per
component`, `[embed] preferred image description: …`, `[embed] HDR output on`.

## Testing

CI has no HDR display: steps 2–4 are tested by hand. Samples: HDR10, HLG,
Dolby Vision profiles 5 and 8. For each, check display HDR on and off, and the
overlay (controls, subtitles) drawn over the video.
