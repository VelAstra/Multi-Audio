# Changelog

All notable changes to **Multi-Audio** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **Linux Support (PipeWire / PulseAudio via `pactl`)**: Added native cross-platform Linux support (`x86_64-unknown-linux-gnu`) with zero regressions to the Windows WASAPI/Direct2D build:
  - Gated `windows`, `windows-core`, `windows-implement`, and `winresource` under `[target.'cfg(windows)'.*]` in `Cargo.toml` and gated Windows-only modules in `src/app/`, `src/audio_engine/`, `src/ui/`, and `tests/unit.rs`.
  - Added `src/audio_engine/linux.rs` (`module-combine-sink` multi-device router with `adjust_time=2` clock-drift compensation, Bluetooth A2DP/HFP classification, self-routing exclusion, per-sink volume/mute/latency offset, and clean teardown restoring the default sink).
  - Added `src/app/linux.rs` CLI & interactive terminal control console (`--list`, `--route-all`, `--route <s1,s2,...>`, `--volume`, `--mute`, `--delay`) plus `packaging/linux/multi-audio.desktop`.
  - Added `rust-linux-build-and-test` (`ubuntu-latest`) to `.github/workflows/ci.yml` and multi-OS `build-windows` + `build-linux` + `publish-release` jobs to `.github/workflows/release.yml` (publishing both Windows `.exe`/installer and Linux `.tar.gz` with combined `SHA256SUMS.txt`).
- **Arbitrary Connected Output Device (`N`-Sink) Support**: Removed the fixed `MAX_SINKS = 16` ceiling, `[AtomicSinkTelemetry; MAX_SINKS]` array, and `"4-device"` assumptions so Multi-Audio can route simultaneously to arbitrarily many connected output devices:
  - Replaced fixed-slot fan-out arrays in `src/core/pipeline.rs` with an intrusive off-thread-allocated `Box<SinkSlotInner>` linked list (`CaptureFanOut` / `SinkSlotProducer`) with unbounded zero-alloc capture-thread `pending_retire_head` staging and off-thread `drain_for_shutdown()` reclamation.
  - Replaced slot-indexed telemetry in `src/core/types.rs` with per-sink `SinkTelemetryHandle(Arc<AtomicSinkTelemetry>)` (eliminating slot-reuse ABA while keeping final `Arc` drops off audio threads) and a monotonic `u64` `slot_id`.
  - Updated `src/audio_engine/control.rs` with `FANOUT_RING_CAP = 256` plus a strictly FIFO `pending_fanout_cmds` staging queue, unbounded `render_exit_tx` channel (preventing shutdown deadlocks for large `N`), and raised `cmd_tx` (`1024`), `event_tx` (`2048`), and `hotplug_tx` (`1024`) capacities.
  - Updated `src/ui/` (`controls.rs`, `renderer.rs`, `window.rs`, `tray.rs`) to read `SinkTelemetryHandle` directly per row, guard `uia_runtime_id` against `i32` overflow, guard Win32 16-bit tray menu IDs (`<= u16::MAX`), and truncate tray `szTip` safely across UTF-16 surrogate pairs.
  - Added `> 16`-sink (`24`, `32`, `64`, and `128` concurrent devices), `66`-device UI/tray/surrogate-emoji, `5,120`-node iterative `Drop`, and off-thread `Arc`/`Box` reclamation coverage across unit, integration, and `audio_sim` zero-allocation tests (`62/62` passing tests).
- **UI Layout Regression Tests (`tests/unit/ui_regression_tests.rs`)**: Added `renderer_status_strip_rects_preserve_gutter_and_bounds_across_widths` and `renderer_devices_header_rects_preserve_gutter_and_bounds_across_widths` (initially added prior to arbitrary-`N` expansion and verified as part of the current `62/62` passing test suite).

### Changed

- **Documentation, Checklists & Skill Synchronization**: Updated `README.md`, `docs/prd/PRD.md`, `docs/architecture/ARCHITECTURE.md`, `docs/adr/ADR-0003-realtime-audio-pipeline.md`, `docs/qa/REAL_DEVICE_CHECKLIST.md`, `docs/qa/TEST_STRATEGY.md`, `docs/qa/TEST_REPORT.md`, `src/core/README.md`, `src/audio_engine/README.md`, `tests/integration/README.md`, and `.agents/skills/wasapi-audio-engine/SKILL.md` to reflect arbitrary `N`-device routing, intrusive zero-alloc fan-out, `SinkTelemetryHandle` telemetry ownership, `62/62` test verification, fresh isolated `portable.flag` live runtime & `PrintWindow` (`796x649` / `640x460`) smoke verification, and rebuilt `dist/` hashes without `MAX_SINKS = 16` or `"4-device"` caps.
- **Documentation, Rules & Skills Baseline Cleanup**: Removed stale Phase-0 placeholder claims across `AGENTS.md`, `CONTRIBUTING.md`, `docs/README.md`, `docs/prd/PRD.md`, `docs/qa/TEST_STRATEGY.md`, `docs/release/RELEASE_PROCESS.md`, `src/**/README.md`, `tests/**/README.md`, `scripts/README.md`, `.agents/rules/03-git-and-verification-gates.md`, `.agents/skills/windows-exe-packaging/SKILL.md`, and `.agents/skills/github-release-flow/SKILL.md`; aligned static CRT (`+crt-static`), `~0.61 MB` binary footprint, canonical `Multi-Audio-vX.Y.Z-*` artifact names, and `-ExecutionPolicy Bypass` script invocation.

### Fixed

- **UI Status & Section Header Gutters (`src/ui/renderer.rs`)**: Fixed right/left bounds for the capture status strip vs `Master Peak` and `"OUTPUT DEVICES (...)"` header vs `status_notice` so labels maintain clean separation down to `640 DIP` minimum window width.
- **High-DPI Initialization (`src/ui/window.rs`)**: Initialized `WindowApp.dpi` immediately from `GetDpiForWindow(hwnd).max(96)` after `CreateWindowExW` before `show_window()`.

## [0.1.0] - 2026-12-28

### Added

- **Core Audio DSP & Lock-Free Pipeline (`src/core/`)** — zero Windows/COM dependencies:
  - `types`: Shared UI/Engine command & event contracts (`EngineCommand`, `EngineEvent`), `MAX_SINKS = 16` pre-allocated `SharedTelemetryTable` atomics (`AtomicSinkTelemetry`, `AtomicMasterTelemetry`), `DeviceTransportKind` jitter/capacity policies (`30 ms` / `160 ms` wired; `80 ms` → `140 ms` / `480 ms` Bluetooth), `SinkRuntimeState`, and `AppConfig` / `RoutingProfile` / `SinkConfig` schemas.
  - `dsp`: Zero-allocation channel matrixing (`1ch`/`2ch`/`5.1`/`7.1`), `10 ms` anti-zipper `GainRamp`, `0–500 ms` crossfaded `DelayLine`, `MeterBallistics` (RMS + decaying peak-hold), subnormal/NaN/Inf sanitization, and soft-clipping knee protection.
  - `resampler`: Slow EWMA/PI `DriftPiController` (`±5000 ppm` clamp, slew-rate limited) and pure-Rust bandlimited Kaiser-windowed sinc `WindowedSincResampler` supporting mixed rates (`8 / 16 / 44.1 / 48 / 96 / 192 kHz`).
  - `pipeline`: Lock-free SPSC `CaptureFanOut` + `SinkDspProcessor` + `CaptureSource` / `RenderSink` simulation traits.
  - `guard`: Legacy endpoint-loopback `Self-Routing Feedback Guard` (`validate_sink_activation`, `endpoint_id_hash`) preventing capture-to-same-endpoint feedback loops.
  - `config`: Atomic JSON persistence (`config.json.tmp` → `sync_all` → `rename`), corrupt-file `.corrupt` backup fallback, `portable.flag` resolution (`./config.json` vs `%APPDATA%\Multi-Audio\config.json`), and deduplicated/clamped sanitization.
- **Windows WASAPI Audio Engine (`src/audio_engine/`)**:
  - `com`: Strict COM MTA isolation (`CoInitializeEx(COINIT_MULTITHREADED)`), MMCSS `"Pro Audio"` thread boosting (`AvSetMmThreadCharacteristicsW`), SSE FTZ/DAZ denormal control, and `WAVEFORMATEXTENSIBLE` helpers.
  - `discovery`: `IMMDeviceEnumerator` enumeration with transport classification (Built-in, Wired, USB, HDMI/DisplayPort, Bluetooth A2DP vs HFP Hands-Free).
  - `capture`: Windows 10 `20348+` / Windows 11 PID-excluded Process Loopback (`VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` + `PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE`) with automatic fallback to default-endpoint loopback (`AUDCLNT_STREAMFLAGS_LOOPBACK`) and `AUDCLNT_BUFFERFLAGS_SILENT` handling.
  - `render`: Shared-mode event-driven per-sink render threads (`IAudioClient` + `AUDCLNT_STREAMFLAGS_EVENTCALLBACK`) with `AUDCLNT_E_DEVICE_INVALIDATED` isolation.
  - `hotplug` & `control`: `IMMNotificationClient` listener, off-thread SPSC ring allocation and retired-slot reclamation, dynamic concurrent-Bluetooth (`>= 2`) jitter scaling, exponential-backoff reconnects, and `RetryCapture` recovery.
- **Native Win32 / Direct2D Desktop UI, Tray & Accessibility (`src/ui/`)**:
  - `window` & `renderer`: Hardware-accelerated Direct2D / DirectWrite UI with Per-Monitor V2 DPI scaling, deferred initialization, live 30–60 Hz meter repainting while visible, `DWMWA_USE_IMMERSIVE_DARK_MODE` dark titlebar via delay-loaded `dwmapi.dll`, a Direct2D curved Bezier multi-output acoustic fan-out brand emblem, `Consolas` tabular live telemetry (`dB`, `ms`, `%`, `ppm`, `kHz`), and full keyboard navigation (`Tab`/`Shift+Tab`, `Space`/`Enter`, `Arrow`, `PageUp`/`PageDown`, `Ctrl+M`, `Esc`).
  - `controls` & `theme`: Warm Obsidian (`#0E0D0C`) dark and Warm Alabaster (`#F6F3EE`) light tactile hardware surfaces paired with a 3-stop Molten Orange gradient accent (`#FF4D00` → `#FF7A1A` → `#FFB020` dark / `#DC3E00` → `#E8530E` → `#FF8C1A` light), device cards (enable toggle, `0–200%` volume slider, mute, `0–500 ms` delay bar + `-`/`+`, RMS/peak meter, `ppm` drift, state badges including `ACTIVE`, `MUTED`, `OFFLINE`, `RECONNECTING`, `BLOCKED (SRC)`, `HFP MONO`, and `ERROR`), profile management (`Save`, `New`, `Delete`), and `ThemeKind::HighContrast` `GetSysColor` bypass (`SPI_GETHIGHCONTRAST`, `WM_THEMECHANGED`, `WM_SYSCOLORCHANGE`) with zero gradient overrides.
  - `tray`: `Shell_NotifyIconW` notification area icon with multi-resolution `SM_CXICON`/`SM_CXSMICON` window (`hIcon`/`hIconSm`) & tray icon loading from 7-layer `assets/multi-audio.ico` (`16, 24, 32, 48, 64, 128, 256` px), dynamic context menu (Show/Hide, Master Mute, Profiles, Devices, Exit), and `TaskbarCreated` Explorer-restart recovery.
  - `accessibility`: Win32 UI Automation (`IRawElementProviderSimple` / `IRawElementProviderFragmentRoot` / Toggle / RangeValue / Invoke) provider support for screen readers.
- **Application Lifecycle, Footprint, Brand Assets & Windows Packaging (`src/app/`, `assets/`, `build.rs`, `installer/`, `scripts/`, `.github/`)**:
  - `single_instance` & `startup`: `Local\VelAstra.MultiAudio.Singleton` single-instance guard + foreground window reveal, and per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` `"--minimized"` startup toggle.
  - Binary optimization & resource embedding: Static CRT (`+crt-static`), `/DELAYLOAD` OS DLLs (including `dwmapi.dll`), release LTO/strip profile (`~0.61 MB` / `644,608` bytes `Multi-Audio.exe`), 7-layer `assets/multi-audio.ico` (`16–256` px), and `assets/app.manifest` (Per-Monitor V2 DPI + Common Controls v6 + `asInvoker`).
  - Brand & installer assets: `assets/logo.svg`, `assets/logo-banner.svg`, `assets/installer-sidebar.bmp`, `assets/installer-header.bmp`, `scripts/generate-brand-assets.ps1`, and Inno Setup 6 custom wizard artwork (`installer/multi-audio.iss` producing `Multi-Audio-v0.1.0-win64-setup.exe`).
  - Packaging, templates & CI/CD: `scripts/check-env.ps1`, `scripts/test.ps1`, `scripts/build.ps1`, `scripts/package.ps1` (`SHA256SUMS.txt` + optional `signtool.exe`), `.github/ISSUE_TEMPLATE/bug_report.md`, `.github/ISSUE_TEMPLATE/feature_request.md`, `.github/PULL_REQUEST_TEMPLATE.md`, `.agents/skills/anti-slop-ui-design/SKILL.md`, and `.github/workflows/ci.yml` (`anti-slop-ui-design` skill frontmatter validation) & `release.yml`.
- **Automated QA & Verification (`tests/`, `docs/`)**:
  - `tests/unit`: SPSC ring buffer, DSP, config persistence, telemetry atomics, UI layout/control/theme palette regressions, and `boundary_probes`.
  - `tests/integration`: Pipeline lifecycle, live parameter updates, feedback guard enforcement, and `boundary_probes`.
  - `tests/audio_sim`: Speaker-less audio simulation harness with synthetic generators (sine, multi-tone, unit impulse, log chirp), zero-allocation real-time assertion guards, `±ppm` clock-drift stress, concurrent Bluetooth jitter bursts, mixed sample-rate/HFP routing, silence transitions, and `AUDCLNT_E_DEVICE_INVALIDATED` fault injection (`51` automated tests total across `lib`, `unit`, `integration`, and `audio_sim`).
  - Documentation & ADRs: `docs/prd/PRD.md`, `docs/architecture/ARCHITECTURE.md`, `docs/architecture/TOOLCHAIN_AUDIT.md`, `docs/adr/ADR-0001` through `ADR-0004`, `docs/qa/TEST_STRATEGY.md`, `docs/qa/REAL_DEVICE_CHECKLIST.md`, and `docs/release/RELEASE_PROCESS.md`.

[Unreleased]: https://github.com/VelAstra/Multi-Audio/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/VelAstra/Multi-Audio/releases/tag/v0.1.0
