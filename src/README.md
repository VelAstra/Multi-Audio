# `src/` — Planned Rust Source Layout (Phase 0 Placeholder)

> **Phase 0 Notice**: This directory contains **placeholder structure only** (`README.md` and `.gitkeep` files). No Rust application source code (`.rs`) or `Cargo.toml` exists yet; implementation begins in Phase 1.

## Planned Module Boundaries

| Directory | Responsibility | Threading / Safety Domain |
|---|---|---|
| [`core/`](core/README.md) | Lock-free SPSC ring buffers, delay lines, channel matrix, gain ramp, PI drift controller, config models | Pure, platform-agnostic Rust; zero allocations on audio hot paths |
| [`audio_engine/`](audio_engine/README.md) | WASAPI capture (process & endpoint loopback), multi-sink `IAudioClient` event-driven renderers, `IMMNotificationClient`, MMCSS `"Pro Audio"` | COM MTA threads; zero panics/locks/allocations in callbacks |
| [`ui/`](ui/README.md) | Win32 `Shell_NotifyIconW` system tray, `TaskbarCreated` recovery, Per-Monitor V2 DPI Win32/Direct2D control window | Single STA UI thread (`COINIT_APARTMENTTHREADED`) |
| [`app/`](app/README.md) | Binary entrypoint (`#![windows_subsystem = "windows"]`), single-instance mutex, UI ↔ engine command/telemetry bridge | Application lifecycle & orchestration |
