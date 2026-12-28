# Multi-Audio

Native Windows desktop application (`.exe`) that routes system audio simultaneously to multiple output devices — including built-in laptop speakers, HDMI/DisplayPort/USB audio interfaces, and **2+ concurrent Bluetooth audio devices** (A2DP / HFP) — with per-device volume, mute, and latency offset compensation.

> **Project Status — Phase 0 (Foundation Bootstrap)**
> This repository is currently in the foundation and architecture bootstrap phase. Documentation, Architecture Decision Records (ADRs), QA/release strategy, CI/CD templates, placeholder directory layout, and Antigravity engineering rules/skills are in place. Application source code (`.rs` / `Cargo.toml`) will be introduced in Phase 1.

---

## Core Goals

- **Simultaneous Multi-Device Output**: Duplicate live Windows system audio (or process-filtered audio on Windows 10 20348+ / Windows 11) to built-in, wired, HDMI/USB, and 2+ Bluetooth endpoints at the same time.
- **Per-Device Controls**: Independent per-sink gain/volume, mute, delay/latency offset (ms) to align Bluetooth A2DP lag with wired speakers, and quick routing presets.
- **Real-Time Audio Reliability**: Lock-free Single-Producer Single-Consumer (SPSC) ring buffers, MMCSS `"Pro Audio"` thread priority, adaptive PI clock-drift resampling across independent hardware crystals, and isolated `IMMNotificationClient` hot-plug recovery.
- **Minimal Footprint**: Native Windows binary targeting **~1.5 – 3.5 MB** portable `.exe`, **~6 – 15 MB** idle RAM, **< 50 ms** cold start, and **zero** external runtime dependencies (no Electron, Chromium, WebView2, or managed VM).

---

## Technology Stack & Footprint Rationale

**Chosen Stack**: **Rust (`x86_64-pc-windows-msvc`) + `windows` (`windows-rs`) + Native Win32 / Direct2D + WASAPI**

| Candidate Stack | Portable `.exe` Size | Idle RAM | Cold Start | External Runtime | Real-Time Audio Fit |
|---|---|---|---|---|---|
| **Rust + `windows-rs` + Win32/Direct2D + WASAPI (Chosen)** | **~1.5 – 3.5 MB** (LTO + strip) | **~6 – 15 MB** | **< 50 ms** | **None** (OS DLLs only) | Optimal: zero GC, compile-time `Send`/`Sync`, lock-free SPSC rings, direct COM/MMCSS |
| C++20 + Win32/Direct2D + WASAPI | ~1.0 – 3.0 MB | ~5 – 12 MB | < 50 ms | None (static CRT) | Comparable footprint, higher manual COM/memory risk |
| .NET 9 (WPF / NativeAOT) | 15 – 80 MB | ~45 – 90 MB | ~200 – 500 ms | .NET 9 (or bundled) | GC pauses / COM interop complexity |
| Tauri v2 (Rust + WebView2) | ~6 – 12 MB | ~80 – 180+ MB | ~300 – 800 ms | WebView2 Runtime | Heavy resident RAM for a background tray utility |
| Electron | ~120 – 200+ MB | ~150 – 300+ MB | ~1 – 2 s | Bundled Chromium + Node | Prohibitive memory and binary footprint |

See [`docs/architecture/ARCHITECTURE.md`](docs/architecture/ARCHITECTURE.md) and [`docs/adr/ADR-0001-tech-stack.md`](docs/adr/ADR-0001-tech-stack.md) for full details.

---

## Repository Layout

```text
Multi Audio/
├── .agents/                  # Project-specific engineering rules & Antigravity skills
├── .github/workflows/        # CI sanity/Cargo checks & Windows .exe release workflows
├── docs/
│   ├── prd/                  # Product Requirements Document
│   ├── architecture/         # System architecture & local toolchain/plugin audit
│   ├── adr/                  # Architecture Decision Records (stack, GPL-3.0, audio pipeline)
│   ├── qa/                   # Speaker-less audio simulation & physical BT test strategy
│   └── release/              # Packaging, signing, & GitHub release process
├── scripts/                  # PowerShell environment check, build, test, and packaging helpers
├── src/                      # Planned Rust module structure (Phase 0 placeholders)
│   ├── app/                  # Entrypoint, single-instance lock, UI<->engine channel
│   ├── audio_engine/         # WASAPI capture/sinks, IMMNotificationClient, resampler, MMCSS
│   ├── core/                 # Shared types, SPSC ring buffer & delay-line contracts
│   └── ui/                   # Win32 system tray (Shell_NotifyIconW) & Direct2D window
├── tests/                    # Unit, integration, and speaker-less audio simulation harnesses
├── AGENTS.md                 # Repository-wide engineering guide & mandatory invariants
├── CHANGELOG.md              # Release history (Keep a Changelog)
├── CONTRIBUTING.md           # Contributor workflow, Conventional Commits, & GPL-3.0 policy
└── LICENSE                   # GNU General Public License v3.0 (GPL-3.0)
```

---

## Local Toolchain Status (Audit Snapshot)

A read-only audit of the local Windows development environment confirmed:
- **Ready**: Git (`2.47.0.windows.2`), GitHub CLI (`gh 2.103.3`), Rust/Cargo (`1.99.1`, `x86_64-pc-windows-msvc` with `clippy` & `rustfmt`), Visual Studio 2022 (`17.14.43` / MSVC `14.44.35207`), Windows SDK (`10.0.26100.0`), .NET SDK (`9.0.320`), Node.js (`v20.18.0`).
- **Notes / Optional for Release Packaging**: `vswhere` reports VS 2022 `isComplete: false` (verify `"Desktop development with C++"` if `cargo build` later hits linker issues); WiX Toolset and Inno Setup 6 are not installed locally (needed only for installer packaging, or handled via CI).

Run the read-only environment audit script anytime:
```powershell
.\scripts\check-env.ps1
```
Full audit details live in [`docs/architecture/TOOLCHAIN_AUDIT.md`](docs/architecture/TOOLCHAIN_AUDIT.md).

---

## License

Multi-Audio is licensed under the **GNU General Public License v3.0 (GPL-3.0)** — see [`LICENSE`](LICENSE) and [`docs/adr/ADR-0002-license-gplv3.md`](docs/adr/ADR-0002-license-gplv3.md). All dependencies must be GPL-3.0-compatible.
