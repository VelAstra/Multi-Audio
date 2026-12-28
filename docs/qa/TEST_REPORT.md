# Automated QA & Verification Report — Multi-Audio `v0.1.0`

**Date**: `2026-12-28`  
**Git Commit**: `2a3506ca291899b9d5e1458f14d9e4da0481419f`  
**Target**: `x86_64-pc-windows-msvc`  
**Test Strategy Reference**: [`docs/qa/TEST_STRATEGY.md`](TEST_STRATEGY.md)  
**Manual Hardware Gate**: [`docs/qa/REAL_DEVICE_CHECKLIST.md`](REAL_DEVICE_CHECKLIST.md)

---

## 1. Executive Summary & Environment

All automated build, lint, static-analysis, unit, integration, speaker-less audio simulation, PE/resource packaging, idle resource, single-instance, config persistence, and clean-exit checks for **Multi-Audio `v0.1.0`** passed with **zero compiler/clippy/linker warnings** and **48/48 tests passing**.

On live uninstrumented startup probing (`timeBeginPeriod(1)` + `SpinWait`/`Yield`), internal window creation (`INT_WIN`) passes the `< 50 ms` budget on both cold (`47.73 ms`) and warm (`33.51–33.86 ms`) launches, whereas black-box cross-process confirmation of Explorer tray registration (`Shell_NotifyIconGetRect == S_OK`, `INT_TRAY`) measures `57.70–58.34 ms` warm (`72.51 ms` cold) due to `~24.5 ms` of out-of-process `explorer.exe` IPC overhead (documented in Section 6).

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
| `.\scripts\test.ps1` | **PASS** (exit `0`, `2m45s`) | `cargo fmt --check` clean; `cargo clippy --all-targets -- -D warnings` **0 warnings**; **0** `LNK4199` linker warnings; **`48/48` tests passed** (`9` lib + `8` `audio_sim` + `8` integration + `23` unit, `0` failed, `0` ignored). |
| `.\scripts\build.ps1 -Profile release -Target x86_64-pc-windows-msvc` | **PASS** (exit `0`, `0.31s`) | Release LTO + stripped binary built cleanly. |
| `.\scripts\package.ps1 -Target x86_64-pc-windows-msvc` | **PASS** (exit `0`, `3.375s`) | Staged `Multi-Audio.exe`, `Multi-Audio-v0.1.0-win64-portable.exe`, `Multi-Audio-v0.1.0-win64-setup.exe`, `LICENSE`, `README.md`, and BOM-free `SHA256SUMS.txt`. |

### Test Breakdown (`48/48` Passed)

- **Crate library unit tests (`src/lib.rs`)**: `9 passed, 0 failed` (`0.47s`)
  - Canonical Process Loopback & PCM `i16` format parsing (`audio_engine::com::tests`)
  - Transport classification for Bluetooth A2DP vs HFP and wired/USB/HDMI (`audio_engine::discovery::tests`)
  - Config deduplication & clamping (`core::config::tests`)
  - Fan-out + sink DSP smoke test (`core::pipeline::tests`)
  - PI drift convergence at `350 ppm` and `+33%` initial fill excess, plus resampler THD+N across all rates (`core::resampler::tests`)
- **Speaker-less audio simulation (`tests/audio_sim.rs`)**: `8 passed, 0 failed` (`125.47s`)
- **Integration suite (`tests/integration.rs`)**: `8 passed, 0 failed` (`29.21s`)
- **Unit suite (`tests/unit.rs`)**: `23 passed, 0 failed` (`1.89s`)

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

### Unit Suite (`tests/unit/` — `23/23` Passed)

- **Ring Buffer** (`ring_buffer.rs`): `rtrb` wrap-around integrity across odd batch sizes (`5,000` frames, zero loss) and full/empty boundary errors.
- **DSP** (`dsp_tests.rs`): `sanitize_sample` (`NaN`/`±Inf`/subnormals/`-0.0`), `soft_clip` (`[-0.85, 0.85]` unity pass, `±100.0` clamped to `[-1.0, 1.0]`), `ChannelMatrix` (`1<->2`, `5.1/7.1 -> 2` ITU-R BS.775 without clipping, `2 -> 5.1/7.1`), `normalize_capture_to_stereo` (`I16`, `I24Packed`, `I32`, `F32`, zero-channel guard), `GainRamp` zipper-free `10 ms` slew, `DelayLine` exact sample delays (`0/10/180/500 ms`) & smooth slew, and `MeterBallistics` (`~15 dB/s` decay to `-90.0 dBFS`).
- **Config Persistence** (`config_tests.rs`): `portable.flag` vs `%APPDATA%\Multi-Audio\config.json` path resolution, atomic `.tmp` + `rename` round-trip, offline saved-device preservation, `.corrupt` backup recovery, and case-insensitive last-wins sink deduplication + clamping (`200%` / `500 ms`).
- **Telemetry Atomics** (`telemetry_tests.rs`): Round-trip across all 9 `SinkRuntimeState` variants (including `AUDCLNT_E_DEVICE_INVALIDATED`) and atomic clamping/master telemetry.
- **UI & Startup Regressions** (`ui_regression_tests.rs`): `TrayMenuModel::from_state` borrow release before telemetry sync, UIA root/child `ProviderOptions_UseComThreading` + `ProviderOptions_ServerSideProvider` COM threading, case-insensitive offline/reconnect/slot-exhaustion `UiState` transitions, and `format_startup_command` quoting + `\\?\` prefix stripping.
- **Unit Boundary Probes** (`unit/boundary_probes.rs`): Extreme resampler sample-rate pairs (`8 kHz .. 192 kHz`, ratios `1/24 .. 24`), rapid `0 <-> 500 ms` `DelayLine` toggling across `8 / 48 / 192 kHz`, Unicode/whitespace config sanitization, and case-insensitive Unicode Feedback Guard checks.

---

## 5. Packaged Artifact, PE & Resource Audit (`dist/`)

### Staged Artifacts & Integrity Checksums

| Artifact | Size (Bytes) | Size (MB) | SHA-256 (Verified Match) |
|---|---|---|---|
| `Multi-Audio.exe` | `643,584` | `0.6138 MB` (`< 5 MB`) | `374113af672b33ca06ce3e0f7c1309ab459a90b7c8623185beef53cb6ff2cadb` |
| `Multi-Audio-v0.1.0-win64-portable.exe` | `643,584` | `0.6138 MB` (`< 5 MB`) | `374113af672b33ca06ce3e0f7c1309ab459a90b7c8623185beef53cb6ff2cadb` |
| `Multi-Audio-v0.1.0-win64-setup.exe` | `2,377,631` | `2.2675 MB` (`< 6 MB`) | `4c7430d7f60071da23efe4e2895ce3d900e6833c9f3860dc1d7b8a0d085949ad` |
| `SHA256SUMS.txt` | `290` | `0.0003 MB` | BOM-free UTF-8 (`HAS_UTF8_BOM=False`), all 3 hashes `MATCH=True` |
| `LICENSE` / `README.md` | `35,823` / `15,266` | `0.0342` / `0.0146` | Included in `dist/` and Inno Setup payload |

### Portable PE Header, Imports & Embedded Resources (`dumpbin`)

- **PE Signature & Subsystem**: `MACHINE=0x8664` (x64), `OPT_MAGIC=0x020B` (PE32+), `SUBSYSTEM=2` (`IMAGE_SUBSYSTEM_WINDOWS_GUI` — zero console flash).
- **Eager Imports (`6` OS DLLs — zero dynamic CRT / `vcruntime140.dll` dependencies via `+crt-static`)**:
  - `api-ms-win-core-synch-l1-2-0.dll`, `bcryptprimitives.dll`, `kernel32.dll`, `user32.dll`, `shell32.dll`, `ntdll.dll`.
- **Delay-Load Imports (`10` OS DLLs)**:
  - `OLEAUT32.dll`, `ole32.dll`, `avrt.dll`, `mmdevapi.dll`, `propsys.dll`, `advapi32.dll`, `uiautomationcore.dll`, `d2d1.dll`, `dwrite.dll`, `gdi32.dll`.
- **Embedded Win32 Resources**:
  - `RT_ICON` (`#3`: `#1..#5` multi-resolution), `RT_GROUP_ICON` (`#14`: `#1`), `RT_VERSION` (`#16`: `FileVersion=0.1.0`, `ProductVersion=0.1.0`, `OriginalFilename=Multi-Audio.exe`, `LegalCopyright=GPL-3.0`), `RT_MANIFEST` (`#24`: `1,750` bytes declaring `asInvoker`, Common Controls v6, `PerMonitorV2`, and `longPathAware`).

---

## 6. Live Runtime Verification & Known Measurement Nuances

Executed in an isolated temporary directory with `portable.flag` present (cleaned up afterward; `%APPDATA%\Multi-Audio` untouched).

### Resource Usage, Single-Instance, Portable Config & Clean Shutdown

| Check | Threshold | Measured Result | Status |
|---|---|---|---|
| **Idle Resident RAM** | `< 20 MB` WS | `WorkingSet64 = 14,991,360 B` (**`14.297 MB`**); `PrivateMemorySize64 = 4,780,032 B` (**`4.559 MB`**) | **PASS** |
| **Idle CPU (3s window)** | `< 2%` | **`0.0648%`** across 8 logical cores (`15.63 ms` CPU time in `3.0s`) | **PASS** |
| **Single-Instance (Normal)** | 2nd launch exits `0`, reveals window, 1 process | `SECOND_EXIT_CODE=0`, `ACTIVE_PROCS=1`, `VISIBLE=False -> True` | **PASS** |
| **Single-Instance (`6.14 ms` Race)** | `< 10 ms` concurrent launches leave 1 process | `DELTA=6.14 ms`, `P1_WAIT=258` (running), `P2_WAIT=0`, `P2_EC=0`, `ACTIVE_PROCS_AFTER_RACE=1` | **PASS** |
| **`WM_CLOSE` & Portable `config.json`** | Hides to tray, writes local `config.json`, `%APPDATA%` untouched | `VISIBLE=False`, `STILL_RUNNING=True`, `CONFIG_EXISTS=True` (`schema_version=1`), `APPDATA_AFTER_EXISTS=False` | **PASS** |
| **`WM_QUERYENDSESSION` / `WM_ENDSESSION`** | Clean session-end exit | `QUERY_RET=1`, `END_RET=0`, `EXITED_CLEANLY=True`, `EXIT_CODE=0` | **PASS** |

### Startup Latency Breakdown & Measurement Nuances (`--minimized`)

Measured with unquantized `timeBeginPeriod(1)` + `Thread.SpinWait(50)` / `Thread.Yield()` probing (`1` cold copy + `5` warm launches):
- `INT_*`: kernel `GetProcessTimes` (`lpCreationTime`) to `GetSystemTimePreciseAsFileTime` at event observation.
- `EXT_*`: external `Stopwatch` from before `Process.Start(...)` to event observation.

| Run | `INT_WIN` (`MainWindow`) | `INT_TRAY` (`Shell_NotifyIconGetRect == S_OK`) | `EXT_WIN` | `EXT_TRAY` |
|---|---|---|---|---|
| `COLD_1` (first-run copy) | `47.73 ms` | `72.51 ms` | `226.45 ms` | `251.23 ms` |
| `WARM_1..5` (`min / median / max`) | **`33.51 / 33.68 / 33.86 ms`** | **`57.70 / 58.18 / 58.34 ms`** | `35.16 / 35.31 / 35.41 ms` | `59.35 / 59.74 / 59.91 ms` |

**Interpretation & Nuances**:
1. **Timer Quantization**: Earlier probes using `Thread.Sleep(1)` without `timeBeginPeriod(1)` quantized results onto 15.6 ms OS scheduler ticks; `timeBeginPeriod(1)` + `SpinWait` removes that measurement artifact.
2. **Defender First-Copy Scan (`COLD_1 EXT_*`)**: On the initial cold launch of a freshly copied unsigned binary (`COLD_1`), Windows Defender / SmartScreen synchronous scan adds ~`178 ms` before process creation (`EXT_WIN = 226.45 ms` vs `INT_WIN = 47.73 ms`).
3. **`INT_WIN` vs `INT_TRAY` (`~24.5 ms` Explorer IPC)**: `INT_WIN` (`33.68 ms` warm / `47.73 ms` cold) already encompasses OS process creation + Rust entrypoint + single-instance mutex + Win32 `MainWindow` creation under the `50 ms` target. `INT_TRAY` (`57.70–58.34 ms` warm / `72.51 ms` cold) additionally waits for `explorer.exe` to process `Shell_NotifyIconW(NIM_ADD)` across processes and acknowledge `Shell_NotifyIconGetRect == S_OK`. Under a strict uninstrumented black-box `Shell_NotifyIconGetRect` threshold, `INT_TRAY` exceeds `50 ms` by ~`8 ms` on warm runs.

---

## 7. Hardware Validation Scope

All automated DSP, resampling, drift, jitter, fault-injection, packaging, PE, and OS runtime checks above are verified. Physical acoustic synchronization and real Bluetooth radio pairing across multi-speaker hardware (laptop built-in speakers + external wired/USB/HDMI speaker + 2 concurrent Bluetooth A2DP devices, A2DP↔HFP switching, sleep/resume, and real hardware 30-minute soak) must be signed off manually on target hardware using [`docs/qa/REAL_DEVICE_CHECKLIST.md`](REAL_DEVICE_CHECKLIST.md) prior to public release.
