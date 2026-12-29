<p align="center">
  <img src="assets/logo-banner.svg" alt="Multi-Audio — Simultaneous Multi-Device Windows Audio Router" width="100%" />
</p>

<p align="center">
  <a href="https://github.com/VelAstra/Multi-Audio/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/VelAstra/Multi-Audio/ci.yml?branch=main&style=flat-square&color=FF6B1A&label=CI" alt="CI Status" /></a>
  <img src="https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-FF6B1A?style=flat-square" alt="Windows 10/11 x64" />
  <img src="https://img.shields.io/badge/Rust-windows--rs%20%2B%20Direct2D-E8530E?style=flat-square" alt="Rust + Direct2D" />
  <img src="https://img.shields.io/badge/Binary-~0.6%20MB%20Portable%20.exe-FFB020?style=flat-square" alt="Binary Footprint" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-1C1916?style=flat-square" alt="GPL-3.0 License" /></a>
</p>

# Multi-Audio

**Simultaneous multi-device Windows audio routing — built-in speakers, wired/USB/HDMI outputs, and 2+ concurrent Bluetooth audio devices in a single ~0.6 MB native `.exe`.**

Multi-Audio (`v0.1.0`) is a native Windows 10/11 desktop utility that captures live system audio and duplicates it in real time across multiple playback endpoints with independent per-device volume, mute, latency/delay offset, live level meters, and saved routing presets—without virtual audio drivers, Electron/WebView2, or managed runtimes.

---

## Features & Capabilities

- **Simultaneous Multi-Device Output**: Route system audio at the same time to arbitrarily many (`N`) connected output devices—including built-in laptop speakers, wired headphones, USB DACs, HDMI/DisplayPort displays, and **2+ concurrent Bluetooth A2DP speakers or headphones**—with no fixed slot limit.
- **Per-Device Audio Controls**:
  - **Enable / Disable** toggle per output device.
  - **Independent Volume Slider (`0%–200%`)** with smooth `10 ms` anti-zipper gain ramping and soft-clip knee protection.
  - **Per-Device Mute** toggle and global **Master Mute** (`Ctrl+M` or tray menu).
  - **Delay / Latency Offset (`0–500 ms` in `1 ms` steps)** with `-` / `+` fine buttons and crossfaded delay lines to align faster wired/built-in speakers with slower Bluetooth A2DP endpoints.
  - **Live Audio Level Meters** displaying real-time RMS level and decaying peak-hold indicators, plus live PI drift readout (`ppm`).
- **Routing Presets / Profiles**: Create, switch, update (`Save`), and delete named routing presets stored locally in JSON. Saved devices that are currently disconnected remain visible as **Offline (Saved)** and automatically resume routing when powered back on or reconnected.
- **System Tray & Window Lifecycle**:
  - Native Windows notification area icon (`Shell_NotifyIconW`) with quick access to **Open Multi-Audio**, **Master Mute**, **Profiles**, **Devices**, and **Exit**.
  - Automatic tray icon re-registration on Explorer restart (`TaskbarCreated`).
  - Optional **Minimize to tray on close** and single-instance activation (`Local\VelAstra.MultiAudio.Singleton`) so re-launching focuses the existing window instead of spawning duplicates.
- **Portable Mode & Optional Startup**:
  - Standard config path: `%APPDATA%\Multi-Audio\config.json`.
  - **Portable Mode**: Place an empty `portable.flag` file beside `Multi-Audio.exe` to store `config.json` in the same folder.
  - Optional **Start with Windows (`--minimized`)** managed cleanly via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (per-user, no UAC elevation).
- **Accessibility & High-DPI Native UI**:
  - **Per-Monitor V2 DPI** scaling (`100%–250%+`).
  - **Windows High Contrast** theme support (`SPI_GETHIGHCONTRAST` + `WM_THEMECHANGED` / `WM_SYSCOLORCHANGE`).
  - **UI Automation (UIA)** provider support for screen readers (Narrator / NVDA) and visible keyboard focus rings.
  - Full keyboard control: `Tab` / `Shift+Tab`, `Space` / `Enter`, `Left` / `Right` (`±1%` or `±1 ms`), `PageUp` / `PageDown` (`±10%` or `±10 ms`), `Ctrl+M` (Master Mute), and `Esc` (hide to tray).

---

## Architecture & Footprint Summary

Multi-Audio is written in **Rust (`x86_64-pc-windows-msvc`)** using **`windows` (`windows-rs`)**, **WASAPI**, **Direct2D / DirectWrite**, and **Win32** with static CRT linking (`+crt-static`), `DWMWA_USE_IMMERSIVE_DARK_MODE` dark titlebar support, Warm Obsidian / Warm Alabaster + 3-stop Molten Orange hardware styling (`Consolas` tabular live telemetry), and 11 delay-loaded OS DLLs (`d2d1.dll`, `dwrite.dll`, `dwmapi.dll`, `uiautomationcore.dll`, `mmdevapi.dll`, `propsys.dll`, `avrt.dll`, `ole32.dll`, `OLEAUT32.dll`, `advapi32.dll`, `gdi32.dll`).

- **Strict COM & Real-Time Thread Isolation**:
  - **UI / Tray Thread (`STA`)**: Win32 message pump, Direct2D rendering, `Shell_NotifyIconW`, config persistence, and UIA. Never holds WASAPI pointers.
  - **Engine Control / Hot-Plug Thread (`MTA`)**: `IMMDeviceEnumerator` + `IMMNotificationClient` device discovery, A2DP/HFP classification, off-thread allocation/reclamation, and exponential-backoff device recovery.
  - **Capture & Per-Sink Render Threads (`MTA`, MMCSS `"Pro Audio"`)**: Shared-mode event-driven WASAPI (`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`), zero heap allocations, zero locks/mutexes, `AUDCLNT_BUFFERFLAGS_SILENT` handling, MXCSR FTZ/DAZ subnormal flushing, and NaN/Inf/soft-clip guards.
- **Lock-Free DSP & Adaptive Drift Compensation**:
  - Dedicated pre-allocated lock-free SPSC ring buffer (`rtrb`) per active sink.
  - Slow **EWMA/PI clock-drift controller** driving a pure-Rust **Kaiser-windowed sinc fractional resampler** (`44.1 / 48 / 96 / 192 kHz` and `8 / 16 kHz` HFP) so independent hardware oscillators stay synchronized over multi-hour sessions.
- **Capture Modes & Feedback Protection**:
  - **Windows 10 Build `20348+` / Windows 11**: Uses **Process Loopback** (`PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE`), allowing all output devices—including the Windows default playback device—to play simultaneously without echo or feedback.
  - **Windows 10 `19041–19045` (Legacy Fallback)**: Uses default-endpoint loopback (`AUDCLNT_STREAMFLAGS_LOOPBACK`) paired with a mandatory **Self-Routing Feedback Guard** that blocks routing back into the captured default endpoint.

### Measured v0.1.0 Footprint & Performance Budgets

| Metric | Target Budget | v0.1.0 Measured / Verified |
|---|---|---|
| **Portable `.exe` (`Multi-Audio.exe`)** | `< 5 MB` | **~0.61 MB** (`644,608` bytes, LTO + stripped + static CRT) |
| **Versioned Portable (`Multi-Audio-v0.1.0-win64-portable.exe`)** | `< 5 MB` | **~0.61 MB** (`644,608` bytes, identical binary) |
| **Windows Installer (`Multi-Audio-v0.1.0-win64-setup.exe`)** | `< 6 MB` | **~2.27 MB** (Inno Setup 6 LZMA2, approximate) |
| **Idle Resident RAM** | `< 20 MB` | **~14.3 MB** working set (`~4.6 MB` private bytes) |
| **Idle / Steady-State CPU** | `< 2%` | **~0.06%** idle (`0.0648%` over 3s) |
| **Startup Latency** | `< 50 ms` | **~33.7 ms** warm `MainWindow` (`47.7 ms` first-run internal `MainWindow`, `~58 ms` including Explorer `Shell_NotifyIconGetRect` IPC) |

See [`docs/architecture/ARCHITECTURE.md`](docs/architecture/ARCHITECTURE.md) and [`docs/adr/`](docs/adr/) for the full design and ADRs.

---

## Installation & Usage

### Option 1: Windows Installer (Recommended)
1. Download `Multi-Audio-v0.1.0-win64-setup.exe` from the [Releases](https://github.com/VelAstra/Multi-Audio/releases) page and verify its SHA-256 hash against `SHA256SUMS.txt`.
2. Run the installer (per-user install to `%LOCALAPPDATA%\Programs\Multi-Audio` by default, no admin rights required; optional Start Menu, Desktop, and "Start Multi-Audio when Windows signs in" tasks).

### Option 2: Standalone Portable Executable
1. Download `Multi-Audio.exe` (or `Multi-Audio-v0.1.0-win64-portable.exe`), rename if desired, and place it in any folder.
2. *(Optional Portable Config)* Create an empty file named `portable.flag` in the same folder as `Multi-Audio.exe` so settings and presets are saved next to the executable in `config.json` instead of `%APPDATA%\Multi-Audio\config.json`.
3. Launch `Multi-Audio.exe` (use `--minimized` to start hidden in the system tray).

> **Note on Windows SmartScreen**: Until Authenticode code signing is configured on official release builds, Windows SmartScreen may prompt on first run for new binaries. Verify the download against `SHA256SUMS.txt` before running.

### Quick Start
1. Start playing audio in any Windows app (browser, Spotify, VLC, game, etc.).
2. Open **Multi-Audio** from the Start Menu or system tray.
3. Check the output devices you want to play simultaneously (for example, your laptop speakers, an external USB/HDMI speaker, and 1–2 Bluetooth headphones).
4. Adjust each device's **Volume (`0–200%`)**, **Mute**, and **Delay (`0–500 ms`)** slider, then click **Save** (or **New**) to store your setup as a preset.

### Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Tab` / `Shift+Tab` | Move keyboard focus across controls |
| `Space` / `Enter` | Toggle focused checkbox/button or open Profile menu |
| `Left` / `Right` Arrow | Adjust focused Volume (`±1%`) or Delay (`±1 ms`) |
| `PageUp` / `PageDown` | Coarse-adjust focused Volume (`±10%`) or Delay (`±10 ms`) |
| `Ctrl+M` | Toggle **Master Mute** |
| `Esc` | Hide window to the system tray |

---

## Bluetooth Multi-Device Sync & Latency Guide

Bluetooth audio codecs (SBC, AAC, aptX, LDAC) inherently add **~120–250 ms** of wireless encode/air/decode latency compared to built-in or wired speakers (**~10–35 ms**).

### Aligning Wired/Built-In Speakers with Bluetooth
1. Leave your slowest **Bluetooth A2DP** device at **`0 ms`** delay (your timing anchor).
2. Add delay to faster **built-in laptop speakers** or **wired/USB/HDMI speakers**—typically **`150–250 ms`**—while playing a percussive track or rhythmic click until echoes disappear and both outputs sound unified.
3. If using **2 Bluetooth A2DP devices** of different models (e.g., over-ear headphones + portable Bluetooth speaker), keep the slower one at `0 ms` and add `10–60 ms` to the faster Bluetooth device if needed.

### Concurrent 2+ Bluetooth Radio Headroom
- A single Bluetooth sink targets an **`80 ms`** jitter buffer (`480 ms` pre-allocated ring capacity).
- When **2 or more Bluetooth sinks** are active simultaneously, the host Bluetooth adapter time-slices ACL radio packets across connections. Multi-Audio detects this automatically and raises each Bluetooth sink's target buffer fill from **`80 ms` → `140 ms`** atomically—without reallocating memory or glitching the already-playing first device.

### Why A2DP Stereo Is Recommended Over HFP Hands-Free Mono
- Windows exposes two endpoints for many Bluetooth headsets:
  - **`Headphones (... Stereo)` — A2DP**: High-quality `44.1 / 48 kHz` stereo playback. **Always use this endpoint for music, movies, and games.**
  - **`Headset (... Hands-Free AG Audio)` — HFP**: Bidirectional telephony profile limited to **`8 / 16 kHz` mono**.
- If a voice call app, browser tab, or **Windows Sound Settings → Recording** opens the headset's Bluetooth microphone, Windows switches the Bluetooth link into HFP mode and lowers audio bandwidth. Multi-Audio keeps routing safely and displays an **`HFP MONO`** quality warning badge—close the app using the Bluetooth microphone (or switch Windows' default microphone to your laptop/USB mic) to restore A2DP stereo.

---

## Troubleshooting

- **A device shows `BLOCKED (SRC)` (Self-Routing Feedback Guard)**:
  - On **Windows 10 builds `19041–19045`**, Process Loopback is unavailable, so Multi-Audio falls back to default-endpoint loopback. Routing audio back into the same endpoint being captured would cause an immediate feedback loop, so Multi-Audio blocks that endpoint with the Self-Routing Feedback Guard.
  - **Fix**: Set your Windows default playback device to a different/unused output (or upgrade to Windows 10 `20348+` / Windows 11, where PID-excluded Process Loopback lets you route to *every* endpoint including the default device).
- **Capture error banner (`Retry Capture`) or silent output after Windows Audio service restart**:
  - Click **Retry Capture** in the top banner. Multi-Audio also monitors `IMMNotificationClient` and automatically reconnects individual sinks with exponential backoff if a device invalidates (`AUDCLNT_E_DEVICE_INVALIDATED`) or Bluetooth powers off/on.
- **Bluetooth audio sounds muffled / mono (`HFP MONO` warning badge)**:
  - Windows switched the headset to Hands-Free Profile (`16 kHz` mono) because an app opened its microphone. Change your communications/input mic in Windows Settings or Discord/Teams to a non-Bluetooth microphone, or disable the Hands-Free Telephony service/endpoint if you do not need the headset mic.
- **System tray icon disappeared after Windows Explorer crashed or restarted**:
  - Multi-Audio listens for Windows' `TaskbarCreated` message and automatically re-registers its tray icon within a moment of Explorer restarting.
- **Where are my settings and presets stored?**
  - Standard install / default portable run: `%APPDATA%\Multi-Audio\config.json`
  - Portable mode (`portable.flag` present next to `Multi-Audio.exe`): `config.json` in the same folder as `Multi-Audio.exe`.
  - Corrupt JSON files are automatically backed up to `config.json.corrupt` before falling back to defaults.

---

## Building & Testing from Source

### Prerequisites
- Windows 10/11 x64
- Rust toolchain (`x86_64-pc-windows-msvc` target, `clippy`, `rustfmt`)
- Visual Studio 2022 Build Tools ("Desktop development with C++") & Windows SDK (`10.0.26100.0` or compatible)
- *(Optional for installer packaging)* [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`ISCC.exe`)

### Commands
```powershell
# 1. Audit local toolchain & environment
.\scripts\check-env.ps1

# 2. Run formatting, clippy (-D warnings), and all unit, integration, and speaker-less audio simulation tests
.\scripts\test.ps1

# 3. Build optimized release Multi-Audio.exe
.\scripts\build.ps1 -Profile release -Target x86_64-pc-windows-msvc

# 4. Stage portable artifacts, Inno Setup installer (if ISCC.exe is installed), and SHA256SUMS.txt into dist\
.\scripts\package.ps1 -Target x86_64-pc-windows-msvc
```

---

## Repository Layout

```text
Multi Audio/
├── .cargo/                   # Static CRT (+crt-static) target configuration
├── .github/workflows/        # CI gates (ci.yml) & tag-triggered release packaging (release.yml)
├── assets/                   # Vector logos (logo.svg, logo-banner.svg), 7-layer icon (multi-audio.ico), installer BMPs, & DPI/asInvoker manifest
│   ├── app.manifest
│   ├── installer-header.bmp
│   ├── installer-sidebar.bmp
│   ├── logo-banner.svg
│   ├── logo.svg
│   └── multi-audio.ico
├── docs/                     # PRD, Architecture, ADRs (0001–0004), QA strategy & checklist, Release docs
├── installer/                # Inno Setup 6 script (multi-audio.iss)
├── scripts/                  # PowerShell audit, test, build, and packaging helpers
├── src/
│   ├── app/                  # Single-instance mutex/IPC, HKCU startup registry, entrypoint wiring
│   ├── audio_engine/         # COM MTA, WASAPI capture/render, discovery, hot-plug, control thread
│   ├── core/                 # Zero-OS DSP, SPSC fan-out, PI drift & sinc resampler, guard, config
│   └── ui/                   # Win32 STA window, Direct2D renderer, controls, theme, tray, UIA
├── tests/
│   ├── unit/                 # Ring buffer, DSP, config, telemetry, UI & boundary probe tests
│   ├── integration/          # Lifecycle, live params, feedback guard, & pipeline boundary probes
│   └── audio_sim/            # Speaker-less audio simulation & zero-allocation verification harness
├── build.rs                  # Win32 resource/manifest embedding & /DELAYLOAD configuration
├── Cargo.toml                # Crate manifest & release LTO/strip profile
├── CHANGELOG.md              # Release history (Keep a Changelog 1.1.0)
├── CONTRIBUTING.md           # Contributor workflow & GPL-3.0 dependency policy
└── LICENSE                   # GNU General Public License v3.0 (GPL-3.0)
```

---

## License

Multi-Audio is licensed under the **GNU General Public License v3.0 (`GPL-3.0`)** — see [`LICENSE`](LICENSE) and [`docs/adr/ADR-0002-license-gplv3.md`](docs/adr/ADR-0002-license-gplv3.md). All crate dependencies must be GPL-3.0-compatible.
