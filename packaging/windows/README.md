# Windows packaging (post-POC, Phase 5)

Planned contents:

- NSIS/MSI config for `tauri build`.
- Bundled `mpv.exe` (+ uosc) under `mpv/` next to the app binary; `platform::mpv_binary()` already looks there.
- WebView2 bootstrapper settings.

The Rust side already compiles the Windows branches: named-pipe mpv IPC and the Credential Manager keyring backend.
