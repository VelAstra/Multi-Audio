# ADR-0001: Technology Stack Selection

- **Status**: Accepted
- **Date**: 2026-12-28
- **Deciders**: VelAstra / Multi-Audio Architecture Bootstrap

---

## Context

Multi-Audio is a Windows desktop utility whose sole job is to capture system audio and simultaneously render it across multiple physical and Bluetooth output devices in real time, sitting unobtrusively in the system tray. Because it runs continuously alongside games, browsers, and media players, it must have:
- Minimal disk and `.exe` footprint (`< 5 MB`).
- Minimal idle memory (`< 20 MB`) and CPU overhead (`< 2%`).
- Deterministic real-time audio callbacks free from garbage-collection pauses.
- Direct, zero-overhead access to Windows COM/WASAPI (`IAudioClient`, `IMMDeviceEnumerator`, `IMMNotificationClient`, `AvSetMmThreadCharacteristicsW`, `ActivateAudioInterfaceAsync`).

---

## Decision

Adopt **Rust (`x86_64-pc-windows-msvc`) + `windows` (`windows-rs`) + Native Win32 / Direct2D + WASAPI**.

---

## Alternatives Evaluated

| Option | Portable `.exe` | Idle RAM | Cold Start | External Runtime | Real-Time Safety | Verdict |
|---|---|---|---|---|---|---|
| **Rust + `windows-rs` + Win32/Direct2D** | **1.5–3.5 MB** | **6–15 MB** | **< 50 ms** | **Zero** | Compile-time `Send`/`Sync`, zero GC, direct COM/MMCSS | **Accepted** |
| C++20 + Win32/Direct2D | 1.0–3.0 MB | 5–12 MB | < 50 ms | Zero (static CRT) | Manual pointer/COM lifetime management | Rejected (higher memory-safety maintenance cost; CMake not on PATH) |
| .NET 9 (WPF / NativeAOT) | 15–80 MB | 45–90 MB | 200–500 ms | .NET 9 (or bundled) | GC pauses & NativeAOT COM friction | Rejected |
| Tauri v2 (Rust + WebView2) | 6–12 MB | 80–180+ MB | 300–800 ms | WebView2 Runtime | WebView2 consumes excessive background RAM | Rejected |
| Electron | 120–200+ MB | 150–300+ MB | 1–2 s | Chromium + Node | Prohibitive binary & RAM bloat | Rejected |

---

## Consequences

### Positive
- Produces a single portable `.exe` under ~3.5 MB with zero runtime installers required on Windows 10/11.
- Rust's type system (`Send`/`Sync`, ownership) enforces clear separation between real-time audio threads and UI/control threads.
- Complete local toolchain (`rustc 1.99.1`, `cargo 1.99.1`, `clippy`, `rustfmt`, MSVC `14.44`, Windows SDK `10.0.26100.0`) is already installed.

### Negative / Trade-offs
- Win32 + Direct2D UI requires writing native Windows layout/rendering code (or a minimal safe wrapper) rather than HTML/CSS.
- Requires disciplined `unsafe` encapsulation around COM/WASAPI FFI calls inside `src/audio_engine/` and `src/ui/`, mitigated by strict module boundaries and `clippy` gates.
