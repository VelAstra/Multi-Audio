# Automated QA & Verification Report — Multi-Audio `v0.1.0`

**Date**: `2026-12-29`  
**Verified Baseline**: `main` post-`17a5767` remediation (`2026-12-29`)  
**Target**: `x86_64-pc-windows-msvc`  
**Test Strategy Reference**: [`docs/qa/TEST_STRATEGY.md`](TEST_STRATEGY.md)  
**Manual Hardware Gate**: [`docs/qa/REAL_DEVICE_CHECKLIST.md`](REAL_DEVICE_CHECKLIST.md)

---

## 1. Executive Summary & Environment

All automated build, lint, static-analysis, unit, integration, speaker-less audio simulation, PE/resource packaging, live UI visual rendering (default and minimum `640x460` sizes), idle resource, single-instance, config persistence, and clean-exit checks for **Multi-Audio `v0.1.0`** passed on `main` post-`17a5767` remediation with **zero compiler/clippy/linker warnings** and **53/53 tests passing**.

On isolated `--minimized` live runtime probing (`portable.flag`), `Multi-Audio.exe` reached confirmed Explorer tray registration (`Shell_NotifyIconGetRect` `hr=0x00000000` `S_OK`) in `241 ms`, held `15.3 MB` working set (`4.6 MB` private) while tray-idle, passed `PrintWindow` visual inspection at both default (`796x649`) and minimum (`640x460`) sizes, and exited cleanly (`0`) on `WM_ENDSESSION` with `0` dangling processes.

### Verified Toolchain & Host Environment

| Component | Version / Path | Status |
|---|---|---|
| **OS / Architecture** | Windows 10/11 x64 (`x86_64-pc-windows-msvc`) | Verified |
| **Rust / Cargo** | `rustc 1.99.1` / `cargo 1.99.1` (`clippy 0.1.99`, `rustfmt 1.10.0-stable`) | `[OK]` |
| **MSVC Toolset (x64)** | Visual Studio 2022 `17.14` / MSVC `14.44.35207` (`cl.exe`, `dumpbin.exe`) | `[OK]` |
| **Windows SDK** | `10.0.26100.0` (`rc.exe`, `signtool.exe`) | `[OK]` |
| **Installer Compiler** | Inno Setup `6.7.3` (`ISCC.exe`) | `[OK]` |
| **Git / GitHub CLI** | `git 2.47.0.windows.2` / `gh 2.103.3` | `[OK]` |

---

## 2. Automated Build, Lint & Test Gates

| Gate Command | Outcome | Key Metrics |
|---|---|---|
| `.\scripts\check-env.ps1` | **PASS** (exit `0`) | All required Rust, MSVC, Windows SDK, and Inno Setup 6 tools verified. |
| `.\scripts\test.ps1` | **PASS** (exit `0`) | `cargo fmt --check` clean; `cargo clippy --all-targets -- -D warnings` **0 warnings**; **0** `LNK4199` linker warnings; **`53/53` tests passed** (`9` lib + `28` unit + `8` integration + `8` audio_sim, `0` failed, `0` ignored). |
| `.\scripts\build.ps1 -Profile release -Target x86_64-pc-windows-msvc` | **PASS** (exit `0`) | Release LTO + stripped binary built cleanly (`37.67s`). |
| `.\scripts\package.ps1 -Target x86_64-pc-windows-msvc` | **PASS** (exit `0`) | Staged `Multi-Audio.exe`, `Multi-Audio-v0.1.0-win64-portable.exe`, `Multi-Audio-v0.1.0-win64-setup.exe` (Inno Setup `6.7.3`), `LICENSE`, `README.md`, and BOM-free `SHA256SUMS.txt`. |

### Test Breakdown (`53/53` Passed)

- **Crate library unit tests (`src/lib.rs`)**: `9 passed, 0 failed`
  - Canonical Process Loopback & PCM `i16` format parsing (`audio_engine::com::tests`)
  - Transport classification for Bluetooth A2DP vs HFP and wired/USB/HDMI (`audio_engine::discovery::tests`)
  - Config deduplication & clamping (`core::config::tests`)
  - Fan-out + sink DSP smoke test (`core::pipeline::tests`)
  - PI drift convergence at `350 ppm` and `+33%` initial fill excess, plus resampler THD+N across all rates (`core::resampler::tests`)
- **Unit suite (`tests/unit.rs`)**: `28 passed, 0 failed`
- **Integration suite (`tests/integration.rs`)**: `8 passed, 0 failed`
- **Speaker-less audio simulation (`tests/audio_sim.rs`)**: `8 passed, 0 failed`

---

## 3. Speaker-Less Audio QA Simulation (`tests/audio_sim/`)

Deterministic simulation runs in [`tests/audio_sim/scenarios.rs`](../../tests/audio_sim/scenarios.rs) using synthetic generators (`SineGenerator`, `MultiToneGenerator`, `UnitImpulseGenerator`, `LogChirpGenerator`, `FaultStreamGenerator`), `VirtualRenderSink` jitter/fault models, and `alloc_guard` (`assert_zero_allocs`):

| Test / Scenario | Scope & Conditions | Verified Assertions & Outcomes |
|---|---|---|
| `zero_alloc_hot_path_audit` | Capture fan-out (`AddSink`, `RetireSink`, `UpdateSourceSampleRate`, `SILENT`, ring overrun) & `SinkDspProcessor` (resampling, mute toggle, delay slew, 200% overdrive, `> CHUNK_FRAMES` `1024`-frame render, underrun) | **0 heap allocations** (`assert_zero_allocs` passed across both capture and render hot paths). |
| `sim_01_mixed_rates_and_profiles_thd_n_and_hfp_downmix` | `48 kHz` capture → `48 kHz` Built-in (`2ch`), `44.1 kHz` BT A2DP (`2ch`), `96 kHz` USB (`2ch`), `16 kHz` BT HFP (`1ch`); 60s `1 kHz` sine + asymmetric `(0.8, 0.0)` HFP downmix + `20 Hz–20 kHz` log chirp | `0` underruns, `0` overruns, THD+N `< -70 dB` across all 4 sinks, exact `0.5*(L+R)` HFP RMS (`0.2828 ± 0.02`), HFP stopband RMS `< 0.002` above `8 kHz` Nyquist. |
| `sim_02_clock_drift_stress_300s_convergence` | 300s (`30,000` × `10 ms` quanta) at `+350 ppm`, `-350 ppm`, and `0 ppm` from nominal `1,440`-frame fill | `0` underruns/overruns; fill converges within `±5%` of target after `200s`; `drift_ppm_x10` tracks within `±5.0 ppm` of injected skew. |
| `sim_02_clock_drift_initial_excess_33pct_300s_convergence` | Same 300s `±350 / 0 ppm` stress starting from `+33%` excess (`1,920` vs `1,440` frames) | `0` underruns/overruns; converges within `±5%` target fill and `±5.0 ppm` accuracy. |
| `sim_03_concurrent_bt_jitter_and_wired_impulse_alignment` | 2 concurrent BT A2DP sinks (`48 kHz` & `44.1 kHz`, `140 ms` target fill + `70 ms` air latency + `0–60 ms` `BurstyBt` stalls) + 1 Built-in wired sink (`30 ms` fill + `180 ms` `DelayLine`); Phase A unit impulse + Phase B 120s multi-tone | Acoustic impulse peaks align within **`<= 2.0 ms`** spread across wired and both BT sinks; `0` underruns/overruns over 120s of `0–60 ms` BT bursts. |
| `sim_04_hotplug_device_invalidated_fault_isolation` | `48 kHz` Built-in + `44.1 kHz` BT A2DP + `96 kHz` USB; inject `AUDCLNT_E_DEVICE_INVALIDATED` on BT sink at `t=10s`, retire off-thread, reconnect at `t=15s` over 30s log chirp | Healthy peer sinks experience `0` underruns, `0` overruns, and `max_sample_step < 0.35` (zero discontinuities); BT sink reconnects cleanly. |
| `sim_05_flagship_4_device_scenario_end_to_end` | 60s concurrent flagship mix: Built-in (`48 kHz`, `+180 ms` delay) + USB/HDMI (`96 kHz`) + BT A2DP #1 (`44.1 kHz`, `+150 ppm`, `0–40 ms` jitter) + BT A2DP #2 (`48 kHz`, `-180 ppm`, `0–60 ms` jitter) | `0` underruns, `0` overruns, strictly finite bounded output, and THD+N `< -70 dB` on all 4 concurrent sinks. |
| `sim_06_mute_ramp_overdrive_and_silent_nan_subnormal_transitions` | `FaultStreamGenerator` (`NaN`, `±Inf`, subnormals, `SILENT`) + `200%` overdrive + rapid 400 ms mute toggles + `500 Hz` sine ramp check | Emits `AUDCLNT_BUFFERFLAGS_SILENT` with exact `0.0` buffers when muted; bounded `[-1.0, 1.0]`; `max_sample_step < 0.18` (click-free mute transitions). |

---

## 4. Integration & Unit Boundary Suites (`tests/integration/`, `tests/unit/`)

### Integration Suite (`tests/integration/` — `8/8` Passed)

- **Self-Routing Feedback Guard** (`feedback_guard.rs`): Enforces blocking captured endpoint IDs (exact & case-insensitive) in `EndpointLoopbackFallback` mode while permitting all endpoints (including default playback) under Win10 `20348+` `ProcessLoopbackActive`.
- **Pipeline Lifecycle** (`pipeline_lifecycle.rs`): Validates `CaptureFanOut` `AddSink`, in-place slot replacement, `RetireSink`, `pending_retire` flush when `retired_rx` is full, zero-frame quanta safety, and `drain_for_shutdown`.
- **Live Parameters & Source Rate Step-Up** (`live_params.rs`): Verifies atomic propagation of `SetSinkVolume` (`100% -> 50%`), `SetSinkMuted`, `SetMasterMute`, `SetSinkDelayMs(25)`, and `44.1 kHz -> 192 kHz` BT ring reallocation (`21,168 -> 92,160` frames, `140 ms` target fill) with `0` overruns.
- **Integration Boundary Probes** (`integration/boundary_probes.rs`):
  - `CaptureFanOut` `MAX_SINKS = 16` saturation and off-thread rejection of the 17th sink via `retired_rx`.
  - Adversarial capture inputs (`NaN`, `±Inf`, denormals, `±1.0`) at `200%` volume with `dst_frames = 0`, `1`, and `4096` (`> CHUNK_FRAMES = 512`).
  - Extreme decimation stability (`192 kHz -> 16 kHz` with `-350 ppm` drift and `192 kHz -> 8 kHz`) over 30s with `0` overruns/underruns.

### Unit Suite (`tests/unit/` — `28/28` Passed)

- **Ring Buffer** (`ring_buffer.rs`): `rtrb` wrap-around integrity across odd batch sizes (`5,000` frames, zero loss) and full/empty boundary errors.
- **DSP** (`dsp_tests.rs`): `sanitize_sample` (`NaN`/`±Inf`/subnormals/`-0.0`), `soft_clip` (`[-0.85, 0.85]` unity pass, `±100.0` clamped to `[-1.0, 1.0]`), `ChannelMatrix` (`1<->2`, `5.1/7.1 -> 2` ITU-R BS.775 without clipping, `2 -> 5.1/7.1`), `normalize_capture_to_stereo` (`I16`, `I24Packed`, `I32`, `F32`, zero-channel guard), `GainRamp` zipper-free `10 ms` slew, `DelayLine` exact sample delays (`0/10/180/500 ms`) & smooth slew, and `MeterBallistics` (`~15 dB/s` decay to `-90.0 dBFS`).
- **Config Persistence** (`config_tests.rs`): `portable.flag` vs `%APPDATA%\Multi-Audio\config.json` path resolution, atomic `.tmp` + `rename` round-trip, offline saved-device preservation, `.corrupt` backup recovery, and case-insensitive last-wins sink deduplication + clamping (`200%` / `500 ms`).
- **Telemetry Atomics** (`telemetry_tests.rs`): Round-trip across all 9 `SinkRuntimeState` variants (including `AUDCLNT_E_DEVICE_INVALIDATED`) and atomic clamping/master telemetry.
- **UI & Startup Regressions** (`ui_regression_tests.rs`): `TrayMenuModel::from_state` borrow release before telemetry sync, UIA root/child `ProviderOptions_UseComThreading` + `ProviderOptions_ServerSideProvider` COM threading, case-insensitive offline/reconnect/slot-exhaustion `UiState` transitions, `format_startup_command` quoting + `\\?\` prefix stripping, `ThemePalette::dark()` / `ThemePalette::light()` 3-stop Molten Orange gradient stops + `ThemePalette::high_contrast()` `COLOR_HIGHLIGHT` fallback verification, and layout non-overlap regression checks (`renderer_status_strip_rects_preserve_gutter_and_bounds_across_widths` and `renderer_devices_header_rects_preserve_gutter_and_bounds_across_widths` across `640 DIP` and wider widths).
- **Unit Boundary Probes** (`unit/boundary_probes.rs`): Extreme resampler sample-rate pairs (`8 kHz .. 192 kHz`, ratios `1/24 .. 24`), rapid `0 <-> 500 ms` `DelayLine` toggling across `8 / 48 / 192 kHz`, Unicode/whitespace config sanitization, and case-insensitive Unicode Feedback Guard checks.

---

## 5. Packaged Artifact, PE & Resource Audit (`dist/`)

### Staged Artifacts & Integrity Checksums

| Artifact | Size (Bytes) | Size (MB) | SHA-256 (Verified Match) |
|---|---|---|---|
| `Multi-Audio.exe` | `644,608` | `0.615 MB` (`< 5 MB`) | `1befc255cec3c298ffa33ea3ddd3d2931f693f1728056483c8167a33e76bc496` |
| `Multi-Audio-v0.1.0-win64-portable.exe` | `644,608` | `0.615 MB` (`< 5 MB`) | `1befc255cec3c298ffa33ea3ddd3d2931f693f1728056483c8167a33e76bc496` |
| `Multi-Audio-v0.1.0-win64-setup.exe` | `2,383,608` | `2.273 MB` (`< 6 MB`) | `42efe9c1ba27ba1925b5c908aeb4cea850da3eb21faf3508232ca132eae376d8` |
| `SHA256SUMS.txt` | `290` | `0.0003 MB` | UTF-8 without BOM, all 3 hashes verified |
| `dist/README.md` / `dist/LICENSE` | `16,783` / `35,823` | `0.0160` / `0.0342` | Included in `dist/` and Inno Setup payload |

### Portable PE Header, Imports & Embedded Resources (`dumpbin` on `Multi-Audio.exe`)

- **PE Signature & Subsystem**: Machine `8664 (x64)`, Magic `20B (PE32+)`, Subsystem `2 (Windows GUI — zero console flash)`.
- **Eager Imports (`6` OS DLLs — zero dynamic CRT / `vcruntime140.dll` dependencies via `+crt-static`)**:
  - `api-ms-win-core-synch-l1-2-0.dll`, `bcryptprimitives.dll`, `kernel32.dll`, `user32.dll`, `shell32.dll`, `ntdll.dll`.
- **Delay-Load Imports (`11` OS DLLs)**:
  - `OLEAUT32.dll`, `ole32.dll`, `avrt.dll`, `mmdevapi.dll`, `propsys.dll`, `advapi32.dll`, `uiautomationcore.dll`, `d2d1.dll`, `dwrite.dll`, `dwmapi.dll`, `gdi32.dll`.
- **Embedded Win32 Resources**:
  - `assets/multi-audio.ico`: `7` PNG-encoded 32-bpp icon layers (`16x16`, `24x24`, `32x32`, `48x48`, `64x64`, `128x128`, `256x256`).
  - `RT_GROUP_ICON` (`#1`), `RT_VERSION` (`FileVersion=0.1.0`, `ProductVersion=0.1.0`, `OriginalFilename=Multi-Audio.exe`, `LegalCopyright=GPL-3.0`), `RT_MANIFEST` (`1,748` bytes declaring `asInvoker`, Common Controls v6, `PerMonitorV2`, and `longPathAware`).

---

## 6. Isolated Live GUI Runtime & Visual Smoke Verification (`portable.flag`)

Executed in an isolated temporary directory with `portable.flag` present (cleaned up afterward; `%APPDATA%\Multi-Audio` untouched).

### Resource Usage, Startup, Icons, Single-Instance & Clean Shutdown

| Check | Threshold | Measured Result | Status |
|---|---|---|---|
| **Visible GUI Startup** | Window + tray registration | **`458 ms`** to visible `MainWindow` (`DPI=96`; `WorkingSet64 = 42.58 MB`, `PrivateMemorySize64 = 20.88 MB`) | **PASS** |
| **`--minimized` Startup Timing** | Window + tray registration | **`241 ms`** to confirmed tray registration (`Shell_NotifyIconGetRect` `hr=0x00000000` `S_OK`, including cross-process `explorer.exe` IPC) | **PASS** |
| **Tray-Idle Resident RAM** | `< 20 MB` WS | WorkingSet **`15.3 MB`** (`< 20 MB`); Private **`4.6 MB`** | **PASS** |
| **Window Class Icons** | Non-null big & small icons | `GCLP_HICON` & `GCLP_HICONSM` both non-null (`SM_CXICON`/`SM_CXSMICON` layers) | **PASS** |
| **Single-Instance Activation** | 2nd launch exits `0` & reveals window | Second launch exits `0` and reveals the hidden `MainWindow` (1 process total) | **PASS** |
| **`WM_CLOSE` & Portable `config.json`** | Hides to tray, writes local `config.json`, `%APPDATA%` untouched | Hides to tray, writes local `config.json` beside exe, `%APPDATA%\Multi-Audio` untouched | **PASS** |
| **`WM_ENDSESSION` Clean Exit** | Clean exit, no lingering processes | Exits cleanly (`0`) with `0` lingering/dangling processes | **PASS** |

### Visual UI Inspection (`PrintWindow` Captures: `796x649` Default & `640x460` Minimum)

Visual inspection of live rendered `PrintWindow` captures at both **default (`796x649` outer / `780x610` client)** and **minimum (`640x460` outer / `624x421` client)** sizes confirmed:
- `DWMWA_USE_IMMERSIVE_DARK_MODE` dark titlebar with crisp application icon.
- 3-stop Molten Orange top accent bar (`#FF4D00` -> `#FF7A1A` -> `#FFB020`).
- Warm Obsidian squircle + Molten Orange curved Bezier multi-output acoustic fan-out brand emblem and outer wave arc.
- Warm Obsidian card surfaces (`#0E0D0C` / `#151311` / `#1C1916`) with `Consolas` tabular live telemetry (`dB`, `ms`, `%`, `ppm`, `kHz`).
- Clear gutter separation between capture status text and `Master Peak: -inf dB`, and between `"OUTPUT DEVICES (0 active)"` and `status_notice`, with zero text clipping or control overlap even at `640x460` minimum window width.

---

## 7. Hardware Validation Scope

All automated DSP, resampling, drift, jitter, fault-injection, packaging, PE, live UI rendering, and OS runtime checks above are verified. However, `docs/qa/REAL_DEVICE_CHECKLIST.md` remains a **manual physical-hardware verification gate outside automated CI/QA**—physical acoustic synchronization and real Bluetooth radio pairing across multi-speaker hardware (laptop built-in speakers + external wired/USB/HDMI speaker + 2 concurrent Bluetooth A2DP devices, A2DP↔HFP switching, sleep/resume, and real hardware 30-minute soak) must be signed off manually on target hardware using [`docs/qa/REAL_DEVICE_CHECKLIST.md`](REAL_DEVICE_CHECKLIST.md) prior to public release.
