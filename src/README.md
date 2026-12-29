# `src/` — Rust Application & Library Source (`v0.1.0`)

`src/` implements the `multi_audio` crate (`lib.rs`) and the `Multi-Audio.exe` GUI binary (`main.rs`).

## Module Boundaries

| Directory / File | Responsibility | Threading / Safety Domain |
|---|---|---|
| [`main.rs`](main.rs) / [`lib.rs`](lib.rs) | GUI subsystem entrypoint (`#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`) and crate module exports | Process startup |
| [`core/`](core/README.md) | Lock-free SPSC ring buffers (`rtrb`), delay lines, channel matrix, gain ramp, windowed-sinc resampler + PI drift controller, feedback guard, config models | Pure, platform-agnostic Rust (`zero windows::*` imports); zero allocations on audio hot paths |
| [`audio_engine/`](audio_engine/README.md) | WASAPI capture (process & endpoint loopback), multi-sink `IAudioClient` event-driven renderers, `IMMNotificationClient`, MMCSS `"Pro Audio"`, off-thread ring control | COM MTA threads; zero panics/locks/allocations in callbacks |
| [`ui/`](ui/README.md) | Win32 `Shell_NotifyIconW` system tray, `TaskbarCreated` recovery, Per-Monitor V2 DPI Win32/Direct2D control window, UIA accessibility, High Contrast themes | Single STA UI thread (`COINIT_APARTMENTTHREADED`) |
| [`app/`](app/README.md) | Application lifecycle, single-instance mutex (`Local\VelAstra.MultiAudio.Singleton`), `HKCU\...\Run` startup helper, UI ↔ engine bridge | Application orchestration |
