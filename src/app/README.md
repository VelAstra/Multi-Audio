# `src/app/` — Application Entrypoint & Wiring (Placeholder)

> **Phase 0 Placeholder** — No `.rs` source files exist yet.

## Planned Responsibilities
- **Process Entrypoint**: Win32 GUI subsystem entrypoint (`#![windows_subsystem = "windows"]` in release) with panic hook diagnostics.
- **Single-Instance Guard**: Named Windows mutex preventing duplicate tray processes and focusing the existing window on relaunch.
- **Bridge**: Non-blocking command and atomic telemetry channels connecting `src/ui/` to `src/audio_engine/`.
