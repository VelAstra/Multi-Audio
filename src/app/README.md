# `src/app/` — Application Entrypoint & Lifecycle (`v0.1.0`)

## Implemented Modules
- **`mod.rs`**: `run()` orchestration wiring config persistence, `AudioEngine` startup, tray/UI event loop, preset switching, and clean shutdown.
- **`single_instance.rs`**: Named Windows mutex (`Local\VelAstra.MultiAudio.Singleton`) preventing duplicate tray processes and activating the existing window via registered message on relaunch.
- **`startup.rs`**: Per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` `"Start with Windows"` (`--minimized`) management without UAC elevation.
