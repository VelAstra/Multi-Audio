# System Architecture — Multi-Audio

## 1. Module Boundaries & Dependency Rules

Multi-Audio enforces a strict layered crate-internal module DAG so pure DSP, lock-free queues, and domain state can be verified headlessly without Windows audio hardware, while COM/WASAPI and Win32/Direct2D remain cleanly isolated:

```text
  src/app/           (Entrypoint, single-instance IPC, config persistence, startup registry, bridge)
     ├──► src/ui/    (STA Win32 message pump, Shell_NotifyIconW, Direct2D/DirectWrite, UIA/MSAA)
     ├──► src/audio_engine/  (MTA COM control, WASAPI capture/render, MMCSS, IMMNotificationClient)
     │       └──► src/core/
     └──► src/core/  (Pure-Rust DSP, SPSC ring buffer, PI drift resampler, delay line, config/IPC types)
             └──► ZERO Windows/COM dependencies! (Testable headlessly via cargo test)
```

### Strict Dependency Invariants
1. **`src/core/` (Zero OS/COM Dependencies)**:
   - Contains **no** `windows::*` imports, COM calls, or Win32 handles.
   - Owns lock-free SPSC audio ring buffers, lock-free control command/retirement queues, channel matrixing, gain ramping, meter ballistics (RMS + peak hold), delay lines (`0–500 ms`), EWMA/PI clock-drift controller, windowed-sinc fractional resampler, soft-clipper/subnormal guards, abstract `CaptureSource`/`RenderSink` traits for `tests/audio_sim/`, and all shared UI <-> Engine IPC/persistence data types.
2. **`src/audio_engine/`**:
   - Depends only on `src/core/` and `windows` (WASAPI, COM MTA, MMCSS, FunctionDiscovery).
   - Never imports `src/ui/` or `src/app/`.
3. **`src/ui/`**:
   - Depends only on `src/core/` and `windows` (Win32, Direct2D, DirectWrite, Shell, Registry, UIA/MSAA).
   - Never holds WASAPI COM pointers or imports `src/audio_engine/`. Communicates exclusively via `EngineCommand` / `EngineEvent` channels and `Arc<SharedTelemetryTable>` atomic snapshots.
4. **`src/app/`**:
   - Binary entrypoint (`#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`), single-instance mutex/IPC, `config.json` load/save, Windows Startup registry helper, and wiring between `src/audio_engine/` and `src/ui/`.

---

## 2. Thread Model & COM Apartment Isolation

| Thread | COM Apartment | Scheduling Priority | Lifecycle & Responsibilities | Real-Time Safety Rules |
|---|---|---|---|---|
| **UI / Tray Thread** (`main`) | `COINIT_APARTMENTTHREADED` (STA) | Normal UI | Win32 message pump, `Shell_NotifyIconW` + `TaskbarCreated` recovery, Direct2D/DirectWrite rendering (~30–60 Hz meter timer when visible), keyboard/UIA accessibility, send `EngineCommand`, poll `EngineEvent` + atomics, persist `config.json`. | Never holds WASAPI COM objects; never blocks on audio loops. |
| **Engine Control / Hot-Plug Thread** | `COINIT_MULTITHREADED` (MTA) | Normal | Owns `IMMDeviceEnumerator` and `IMMNotificationClient`, classifies A2DP/HFP/wired devices, allocates `SpscRingBuffer` + `DelayLine` + `Resampler` + `SinkTelemetryHandle` + `Box<SinkSlotInner>` nodes off-thread, activates `IAudioClient` for capture/render, stages & pushes `AddSink`/`RetireSink` via FIFO queue + `rtrb` command ring (`256` cap with `pending_fanout_cmds` staging), reclaims retired sink memory (`retired_rx` + `drain_for_shutdown`), manages exponential-backoff reconnects. | Never runs sample loops; all heap alloc/free happens here. |
| **Capture / Fan-Out Thread** | `COINIT_MULTITHREADED` (MTA) | MMCSS `"Pro Audio"` (`AvSetMmThreadCharacteristicsW`) | Captures system audio via `IAudioCaptureClient`, checks `AUDCLNT_BUFFERFLAGS_SILENT`, drains `CaptureControlCmd` into an unbounded intrusive lock-free linked list (`CaptureFanOut`) of off-thread-allocated `SinkSlotProducer` nodes, writes `f32` stereo frames into each active sink's SPSC producer, updates master level atomics, and stages retired nodes into `retired_tx` / intrusive `pending_retire_head`. | **Zero heap alloc/free, zero Mutex/RwLock, zero I/O/logging, zero panics, MXCSR FTZ+DAZ enabled.** |
| **Per-Sink Render Thread** (1 per active sink) | `COINIT_MULTITHREADED` (MTA) | MMCSS `"Pro Audio"` (`AvSetMmThreadCharacteristicsW`) | Waits on `WaitForMultipleObjects([audio_event, stop_event], 200ms)`, reads from sink's dedicated SPSC consumer, runs delay line + EWMA/PI drift resampler + channel matrix + smooth gain/mute ramp + RMS/peak metering + soft-clip, fills `IAudioRenderClient`, handles `AUDCLNT_E_DEVICE_INVALIDATED` cleanly. | **Zero heap alloc/free, zero Mutex/RwLock, zero I/O/logging, zero panics, MXCSR FTZ+DAZ enabled.** |

---

## 3. High-Level Audio Pipeline Topology

```text
  [WASAPI Capture Thread (MTA, MMCSS "Pro Audio")]
    ├── Mode A (Win10 20348+ / Win11): Process Loopback
    │     (ActivateAudioInterfaceAsync: VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK
    │      PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE on own PID)
    └── Mode B (Legacy Fallback < 20348): Default Endpoint Loopback
          (AUDCLNT_STREAMFLAGS_LOOPBACK + Self-Routing Feedback Guard)
          │
          ▼  (Sanitized f32 stereo frames; AUDCLNT_BUFFERFLAGS_SILENT -> 0.0)
  [Capture Fan-Out (Intrusive Off-Thread-Allocated Sink List, Arbitrary N, Zero-Alloc)]
    ├──► [SPSC Ring #1] ──► [Sink Thread #1: Built-in Speakers  (+delay ms)]
    ├──► [SPSC Ring #2] ──► [Sink Thread #2: External USB/HDMI  (+delay ms)]
    ├──► [SPSC Ring #3] ──► [Sink Thread #3: Bluetooth A2DP #1  (high jitter cushion)]
    ├──► [SPSC Ring #4] ──► [Sink Thread #4: Bluetooth A2DP #2  (high jitter cushion)]
    └──► [SPSC Ring #N] ──► [Sink Thread #N: Any additional active endpoint...]
                                  ▲                        │
  [Control Thread (MTA)] ─────────┘                        ▼ (Per-Sink SinkTelemetryHandle)
    ├── IMMDeviceEnumerator / IMMNotificationClient   [UI Thread (STA, Direct2D)]
    ├── Off-thread Box<SinkSlotInner> & Arc alloc/reclaim (Meters, Cards, Tray, Config)
    └── Lock-free CaptureControlCmd / RetiredSlot queues (+ FIFO pending staging)
```

---

## 4. Audio Capture & Self-Routing Feedback-Loop Prevention

1. **Primary Capture Path — Process Loopback (`Windows 10 Build 20348+` / `Windows 11`)**:
   - Invokes `ActivateAudioInterfaceAsync` targeting `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` with `AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: GetCurrentProcessId(), ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE }`.
   - Because `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` returns `E_NOTIMPL` from `IAudioClient::GetMixFormat()`, capture initialization passes an explicit `WAVEFORMATEXTENSIBLE` (`48_000 Hz, 2ch, IEEE_FLOAT`) directly to `IAudioClient::Initialize`.
   - Because Windows' audio engine excludes all streams rendered by Multi-Audio's own process tree, Multi-Audio can safely route audio to **every** endpoint simultaneously, including the Windows default playback device, with zero echo or feedback loop.
2. **Legacy Fallback Path — Default-Endpoint Loopback (`Windows 10 19041–19045` or capability fallback)**:
   - Activates the default `eRender` (`eConsole` / `eMultimedia`) `IMMDevice` with `AUDCLNT_STREAMFLAGS_LOOPBACK`, reads its native `GetMixFormat()` (`44.1/48/96/192 kHz`, `i16/i24/i32/f32`, `1ch/2ch/5.1/7.1`), and normalizes frames zero-alloc to canonical `[f32; 2]` stereo prior to `CaptureFanOut`.
   - **Mandatory Self-Routing Feedback Guard**:
     - The engine records `captured_endpoint_id` (and `PKEY_AudioEndpoint_GUID`).
     - Both the UI state and the engine's `EnableSink` validator **strictly forbid** activating `captured_endpoint_id` as a render sink, marking it `BlockedByFeedbackGuard`.
     - If `IMMNotificationClient::OnDefaultDeviceChanged` switches the Windows default render device onto an active Multi-Audio sink while in Legacy Loopback mode, the control thread **immediately mutes/retires** that sink (or rebinds loopback if a safe non-loopback configuration exists) and notifies the UI (`CaptureModeStatus`) before feedback can build.
3. **Capture Silence & Format Hygiene**:
   - If `IAudioCaptureClient::GetBuffer` returns `AUDCLNT_BUFFERFLAGS_SILENT` or `ptr.is_null()`, never dereference driver memory; emit deterministic `0.0_f32` frames.
   - Always call `ReleaseBuffer(num_frames)` even when a downstream sink ring is temporarily full (incrementing atomic `overrun_count` instead of stalling capture).

---

## 5. Multi-Device Clock Drift, Resampling & Bluetooth Sync Strategy

### 5.1 Universal Shared-Mode Event-Driven Rendering
- All render sinks use `IAudioClient::Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, buffer_duration, 0, mix_format, None)`.
- `IAudioClient3` is **not** used as the baseline because it rejects `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM` and fails on many Bluetooth A2DP/HFP and HDMI drivers.

### 5.2 Independent Crystal Clocks & EWMA/PI Drift Resampler
- Built-in HDA codecs, USB DACs, HDMI displays, and Bluetooth controllers operate on independent oscillators (`±50 to ±500 ppm` skew).
- Each sink thread tracks its SPSC ring buffer fill level (`fill_frames`) against `target_fill_frames`:
  1. Compute normalized error: `err = (fill_frames - target_fill_frames) / target_fill_frames`.
  2. Smooth `err` with a slow Exponentially Weighted Moving Average (`tau = 2.0 s`) so transient Windows scheduler jitter or Bluetooth packet bursts do not induce audible pitch wobble.
  3. Update clamped PI integral state (`err_int = clamp(err_int + err * dt, -0.5, 0.5)`) and compute fractional ratio adjustment:
     `adj = clamp(kp * err_ewma + ki * err_int, -0.005, 0.005)` (`±5000 ppm` max) with slew-rate limiting (`<= 50 ppm/s`).
  4. Feed `effective_ratio = (src_rate / dst_rate) * (1.0 + adj)` into a **pure-Rust zero-allocation bandlimited windowed-sinc fractional resampler** (Kaiser-windowed sinc LUT + fixed `[f32; 2]` history ring, scaling lowpass cutoff by `min(1.0, 1.0 / ratio)` during downsampling such as `48 kHz -> 16 kHz` BT HFP or `96 kHz -> 44.1 kHz`) so mixed rates (`44.1 / 48 / 96 / 16 kHz`) and oscillator drift are resolved without aliasing in a single continuous pass.

### 5.3 Channel Matrixing, Gain Ramping, Delay Lines & Output Safety
- **Channel Matrix**:
  - `1ch` Mono → `2ch` Stereo: `L = M, R = M`.
  - `2ch` Stereo → `1ch` Mono (Bluetooth HFP): `M = 0.5 * (L + R)`.
  - `5.1 / 7.1` → `2ch` Stereo (capture normalization): ITU-R BS.775 coefficients normalized against clipping.
  - `2ch` Stereo → `5.1 / 7.1`: Front `FL = L, FR = R` (zeroed surround/center/LFE to preserve stereo imaging without artificial reverb).
- **Per-Sink Delay Line (`0–500 ms`)**: Pre-allocated circular buffer (`MAX_DELAY_MS = 500` at source rate) with smooth linear crossfade when `delay_ms` is adjusted by the user so wired/built-in speakers can match slower Bluetooth A2DP headphones.
- **Gain & Mute Smoothing**: Linear `10 ms` ramp on volume (`0.0–2.0`, i.e., `0%–200%`) and mute transitions; soft-clipping knee limiter (`[-1.0, 1.0]`) + `!is_finite()` and subnormal (`|x| < 1e-24 => 0.0`) guards before integer/float output conversion.

### 5.4 Bluetooth A2DP vs. HFP & Concurrent 2+ BT Jitter Scaling
- **Endpoint Classification**:
  - `BluetoothA2dp`: Friendly name / form factor indicates wireless stereo (`2ch`, `44.1` or `48 kHz`). Baseline SPSC target fill: `80 ms` (pre-allocated capacity `480 ms`).
  - `BluetoothHfp`: `"Hands-Free AG Audio"` or `1ch` `8/16 kHz` wireless headset endpoint. Surfaces `HfpQualityWarning` badge in UI and cleanly resamples/downmixes to mono without disrupting A2DP sinks (pre-allocated capacity `480 ms`).
  - `WiredOrBuiltin` / `UsbOrHdmi`: Baseline SPSC target fill: `30 ms` (pre-allocated capacity `160 ms`).
- **Concurrent 2+ Bluetooth Radio Contention**:
  - When `active_bluetooth_sinks >= 2`, the host Bluetooth controller time-slices ACL packets across devices, increasing wakeup jitter.
  - All Bluetooth SPSC rings (`rtrb::RingBuffer<[f32; 2]>`) are pre-allocated up front to the full `480 ms` capacity (`~192 KB` at `48 kHz` stereo `[f32; 2]`); when `active_bluetooth_sinks >= 2`, the control thread only updates `AtomicSinkTelemetry.target_fill_frames` (`80 ms -> 120–160 ms`) atomically so connecting a 2nd Bluetooth device never reallocates or glitches an already-active 1st Bluetooth sink.

---

## 6. Explicit IPC, Internal API & Persistence Contracts

### 6.1 Internal UI <-> Engine Contract (`src/core/types.rs` & `src/core/pipeline.rs`)
Communication between STA UI (`src/ui/`) and MTA Engine (`src/audio_engine/`) uses a bounded non-blocking command channel (`UI -> EngineControl`, cap `1024`), a bounded event channel (`EngineControl -> UI`, cap `2048`), an unbounded `render_exit_tx` channel so `N` exiting render threads never deadlock shutdown, and per-sink `SinkTelemetryHandle(Arc<AtomicSinkTelemetry>)` snapshots alongside `Arc<SharedTelemetryTable>` (`master: AtomicMasterTelemetry`). Because each sink activation allocates its own `SinkTelemetryHandle` off-thread (never reusing global array indices) and `ControlState` / `CaptureFanOut` hold clones until off-thread reclamation, slot-reuse ABA is eliminated and audio threads never execute the final `Arc` drop:

```rust
pub type EndpointId = String; // WASAPI IMMDevice::GetId() UTF-8 string

#[derive(Clone)]
pub struct SinkTelemetryHandle(Arc<AtomicSinkTelemetry>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceTransportKind {
    BuiltInSpeakers,
    WiredHeadphones,
    UsbAudio,
    HdmiDisplayPort,
    BluetoothA2dp,
    BluetoothHfp,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureModeStatus {
    ProcessLoopbackActive { excluded_pid: u32 },
    EndpointLoopbackFallback { captured_endpoint_hash: u64 },
    Error { hresult: i32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinkRuntimeState {
    Inactive,
    Starting,
    ActiveStreaming,
    Muted,
    OfflineSaved,
    Reconnecting { attempt: u32 },
    BlockedByFeedbackGuard,
    HfpQualityWarning,
    DeviceError { hresult: i32 },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SinkConfig {
    pub endpoint_id: EndpointId,
    pub display_name: String,
    pub enabled: bool,
    pub volume_percent: u16, // 0..=200 (100 = unity 0 dB)
    pub muted: bool,
    pub delay_ms: u16,       // 0..=500
}

#[derive(Debug, Clone)]
pub struct DeviceDescriptor {
    pub endpoint_id: EndpointId,
    pub friendly_name: String,
    pub transport: DeviceTransportKind,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub is_default_render: bool,
    pub is_online: bool,
    pub blocked_by_feedback_guard: bool,
    pub telemetry: Option<SinkTelemetryHandle>,
}

#[derive(Debug, Clone)]
pub enum EngineCommand {
    SetMasterMute(bool),
    SetSinkEnabled { endpoint_id: EndpointId, enabled: bool },
    SetSinkVolume { endpoint_id: EndpointId, volume_percent: u16 },
    SetSinkMuted { endpoint_id: EndpointId, muted: bool },
    SetSinkDelayMs { endpoint_id: EndpointId, delay_ms: u16 },
    ApplyProfile(RoutingProfile),
    RefreshDevices,
    RetryCapture,
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    DevicesSnapshot {
        capture_mode: CaptureModeStatus,
        master_muted: bool,
        devices: Vec<DeviceDescriptor>,
    },
    SinkStateChanged {
        endpoint_id: EndpointId,
        state: SinkRuntimeState,
        telemetry: Option<SinkTelemetryHandle>,
    },
    CaptureHealthChanged(CaptureModeStatus),
}

// Lock-free atomic telemetry polled by UI on 30-60 Hz paint tick (when visible):
pub struct SinkTelemetrySnapshot {
    pub rms_db_x10: i16,     // -900..=0 (-90.0 dBFS to 0.0 dBFS)
    pub peak_db_x10: i16,    // Decaying peak hold
    pub drift_ppm_x10: i16,  // Current PI drift compensation in 0.1 ppm units
    pub buffer_fill_pct: u8, // 0..=100
    pub underruns: u32,
    pub overruns: u32,
    pub state: SinkRuntimeState,
}

pub struct SharedTelemetryTable {
    pub master: AtomicMasterTelemetry,
}

// Intrusive zero-alloc lock-free fan-out in src/core/pipeline.rs:
pub struct SinkSlotProducer {
    inner: Box<SinkSlotInner>, // allocated & dropped strictly off audio threads
}

pub enum CaptureControlCmd {
    AddSink(SinkSlotProducer),
    RetireSink { slot_id: u64 },
    UpdateSourceSampleRate(u32),
}

pub struct CaptureFanOut {
    active_head: Option<Box<SinkSlotInner>>,
    pending_retire_head: Option<Box<SinkSlotInner>>,
    cmd_rx: rtrb::Consumer<CaptureControlCmd>,
    retired_tx: rtrb::Producer<SinkSlotProducer>,
    master_meter: MeterBallistics,
}
```

### 6.2 Single-Instance OS IPC Contract
- On startup, `src/app/` creates a Windows named mutex: `Local\VelAstra.MultiAudio.Singleton`.
- If `GetLastError() == ERROR_ALREADY_EXISTS`:
  - Locate the existing hidden/visible window by registered class name `"VelAstra.MultiAudio.MainWindow"` via `FindWindowW`.
  - Post registered window message `WM_MULTI_AUDIO_SHOW` (`RegisterWindowMessageW("VelAstra.MultiAudio.ShowWindow")`) — or `WM_COPYDATA` if future CLI args are forwarded — call `AllowSetForegroundWindow`, and exit with code `0` immediately (`< 5 ms`, zero duplicate tray icons or audio hooks).

### 6.3 Configuration, Profiles & Startup Persistence Schema
- **Storage Location**:
  - Standard mode: `%APPDATA%\Multi-Audio\config.json`
  - Portable mode: If a file named `portable.flag` exists adjacent to `Multi-Audio.exe`, read/write `./config.json` beside the executable.
- **Atomic Writes**: Serialize to `config.json.tmp` in the same directory, flush, and atomically replace via `std::fs::rename` / `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` so sudden power loss never corrupts user presets.
- **JSON Schema (`schema_version = 1`)**:
  ```json
  {
    "schema_version": 1,
    "master_muted": false,
    "active_profile_id": "living-room-multi",
    "app_settings": {
      "start_with_windows": false,
      "minimize_to_tray_on_close": true,
      "start_minimized": false
    },
    "profiles": [
      {
        "id": "living-room-multi",
        "name": "Living Room Multi-Output",
        "sinks": [
          {
            "endpoint_id": "{0.0.0.00000000}.{...}",
            "display_name": "Speakers (Realtek Audio)",
            "enabled": true,
            "volume_percent": 85,
            "muted": false,
            "delay_ms": 180
          }
        ]
      }
    ]
  }
  ```
- **Offline Device Preservation**: If a `SinkConfig` in the active profile has an `endpoint_id` not currently present in `IMMDeviceEnumerator`, keep it in the UI list as `OfflineSaved` (never silently delete it from the user's preset) and auto-attach when `IMMNotificationClient` reports `DEVICE_STATE_ACTIVE`.
- **Start with Windows**: Managed strictly via per-user registry key `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`, value name `"Multi-Audio"`, value data `"\"C:\Path\To\Multi-Audio.exe\" --minimized"`. Toggling off deletes the value cleanly.

### 6.4 Binary Artifact Naming, Resource Embedding & Brand Assets
- User-facing portable executable name: **`Multi-Audio.exe`** (`Cargo.toml` sets `[[bin]] name = "Multi-Audio"` so `cargo build --release --target x86_64-pc-windows-msvc` emits `target\x86_64-pc-windows-msvc\release\Multi-Audio.exe`).
- `build.rs` embeds `assets/multi-audio.ico` (7 PNG-encoded layers: `16, 24, 32, 48, 64, 128, 256` px), `assets/app.manifest` (Per-Monitor V2 DPI, Common Controls v6, `asInvoker`), and `/DELAYLOAD` directives for 11 OS DLLs (`d2d1.dll`, `dwrite.dll`, `dwmapi.dll`, `uiautomationcore.dll`, `mmdevapi.dll`, `propsys.dll`, `avrt.dll`, `OLEAUT32.dll`, `ole32.dll`, `advapi32.dll`, `gdi32.dll`).
- Brand and installer visual assets under `assets/` (generated via `scripts/generate-brand-assets.ps1`):
  - `assets/logo.svg` & `assets/logo-banner.svg`: Vector brand mark and repository banner sharing the multi-output acoustic fan-out geometry on Warm Obsidian + 3-stop Molten Orange.
  - `assets/multi-audio.ico`: 7-resolution Windows application/tray icon (`16..256` px).
  - `assets/installer-sidebar.bmp` (`164x314`) & `assets/installer-header.bmp` (`55x55`): Custom Inno Setup 6 wizard artwork wired in `installer/multi-audio.iss`.
- Release packaging (`scripts/package.ps1` and `.github/workflows/release.yml`) stages:
  - `dist/Multi-Audio.exe` (and versioned `dist/Multi-Audio-vX.Y.Z-win64-portable.exe`)
  - `dist/Multi-Audio-vX.Y.Z-win64-setup.exe` (Inno Setup 6 installer)
  - `dist/SHA256SUMS.txt` + `LICENSE` + `README.md`

---

## 7. UI Wireframes, State Machine & Accessibility Contract

### 7.1 Main Control Window (Win32 + Direct2D/DirectWrite, Per-Monitor V2 DPI)

- **Tactile Hardware Theme (`src/ui/theme.rs`, `src/ui/renderer.rs`)**:
  - **Dark (`ThemeKind::Dark`)**: Warm Obsidian surfaces (`#0E0D0C` base, `#151311` header/footer, `#1A1714` status strip, `#1C1916` active cards, `#2E2823` borders) with a 3-stop Molten Orange gradient (`#FF4D00` → `#FF7A1A` → `#FFB020`).
  - **Light (`ThemeKind::Light`)**: Warm Alabaster surfaces (`#F6F3EE` base, `#FFFFFF` header/cards, `#EFEAE2` status strip, `#DDD5CA` borders) with a 3-stop Molten Orange gradient (`#DC3E00` → `#E8530E` → `#FF8C1A`).
  - **Immersive Dark Titlebar (`src/ui/window.rs`)**: `DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)` via delay-loaded `dwmapi.dll` synchronizes the native window caption bar with `ThemeKind::Dark`.
  - **Brand Emblem & Tabular Telemetry (`src/ui/renderer.rs`)**: Header renders a Direct2D curved Bezier multi-output acoustic fan-out emblem on an obsidian squircle (`#1C1815` → `#0E0D0C`) matching `assets/logo.svg`, `assets/logo-banner.svg`, and `assets/multi-audio.ico`. `Segoe UI` renders UI labels/titles while `Consolas` (`mono_small`, `mono_center`, `mono_right`) renders all live numeric telemetry (`dB`, `ms`, `%`, `ppm`, `kHz`) without horizontal digit jitter.
  - **Multi-Resolution Icons (`src/ui/tray.rs`, `src/ui/window.rs`)**: Window `hIcon` uses `SM_CXICON`/`SM_CYICON` (`load_app_icon_large()`), while `hIconSm` and `TrayManager` use `SM_CXSMICON`/`SM_CYSMICON` (`load_app_icon_small()`) from 7-layer `assets/multi-audio.ico`.

```text
+-------------------------------------------------------------------------+
| [FanOut] Multi-Audio                        [Master Mute] [Hide] [Close]|
+-------------------------------------------------------------------------+
| (*) Capture: Process Loopback (Self-Excluded PID ...) | 48.0 kHz  -inf  |
| Profile: [ Living Room Multi-Output v ]  [Save] [New] [Delete]          |
+-------------------------------------------------------------------------+
| OUTPUT DEVICES (4 active · 2 BT devices (concurrent radio jitter cushion))|
|                                                                         |
| +---------------------------------------------------------------------+ |
| | [x] [SPK] Speakers (Realtek(R) Audio)           48.0k 2ch  [ACTIVE] | |
| |     Vol [========|---] 85%   [Mute]  Delay [-][ 180 ms ][+]         | |
| |     Lvl [||||||||||||||......^   ] -12.4 dB         +12 ppm · 48%   | |
| +---------------------------------------------------------------------+ |
| | [x] [USB] USB-C / HDMI External Speaker         48.0k 2ch  [ACTIVE] | |
| |     Vol [==========|-] 100%  [Mute]  Delay [-][ 180 ms ][+]         | |
| |     Lvl [|||||||||||||||.....^   ] -10.1 dB          -4 ppm · 49%   | |
| +---------------------------------------------------------------------+ |
| | [x] [BT ] WH-1000XM5 (Stereo)                   44.1k 2ch  [ACTIVE] | |
| |     Vol [==========|-] 100%  [Mute]  Delay [-][   0 ms ][+]         | |
| |     Lvl [|||||||||||||||.....^   ] -10.1 dB         +85 ppm · 52%   | |
| +---------------------------------------------------------------------+ |
| | [x] [BT ] AirPods Pro (Stereo)                  48.0k 2ch  [ACTIVE] | |
| |     Vol [============] 120%  [Mute]  Delay [-][  15 ms ][+]         | |
| |     Lvl [||||||||||||||||....^   ]  -8.5 dB        -110 ppm · 50%   | |
| +---------------------------------------------------------------------+ |
| | [ ] [BT ] Bose QC (Hands-Free AG)               16.0k 1ch [HFP MONO]| |
| +---------------------------------------------------------------------+ |
|                                                                         |
| [ ] Start with Windows (--minimized)   [x] Minimize to tray on close    |
+-------------------------------------------------------------------------+
```

### 7.2 System Tray Context Menu (`Shell_NotifyIconW`)
```text
+--------------------------------------+
| Open Multi-Audio                     |
|--------------------------------------|
| [ ] Master Mute                      |
|--------------------------------------|
| Profiles >                           |
|   (*) Living Room Multi-Output       |
|   ( ) Dual Headphones                |
| Devices >                            |
|   [x] [SPK] Speakers (Realtek Audio) |
|   [x] [USB] USB-C / HDMI Speaker     |
|   [x] [BT] WH-1000XM5 (Stereo)       |
|   [x] [BT] AirPods Pro (Stereo)      |
|--------------------------------------|
| Exit Multi-Audio                     |
+--------------------------------------+
```

### 7.3 Device Card UI State Machine
Every device row renders one deterministic state badge and interactive affordance (`src/ui/renderer.rs`):
1. **`ActiveStreaming`**: `ACTIVE` pill (`success` brush) + molten-orange left accent rail; enable checked; live RMS + decaying peak-hold meter animated at 30 Hz while visible; `Consolas` drift (`ppm`) and ring fill (`%`) telemetry.
2. **`Muted`**: `MUTED` pill (`warning` brush); volume slider preserved; meter silenced; `AUDCLNT_BUFFERFLAGS_SILENT` active.
3. **`OfflineSaved`**: `OFFLINE` pill on dimmed card; retains saved volume/delay; auto-transitions to `ActiveStreaming` when device reconnects; includes `[Remove]` button (`ControlId::DeviceRemoveOffline`).
4. **`Reconnecting`**: `RECONNECTING` pill (`warning` brush); exponential backoff active after `AUDCLNT_E_DEVICE_INVALIDATED`; peer sinks unaffected.
5. **`BlockedByFeedbackGuard`**: Disabled toggle + `BLOCKED (SRC)` pill (`danger` brush); row 3 displays `"Blocked by Self-Routing Feedback Guard (cannot route legacy loopback back into default capture source)"`.
6. **`HfpQualityWarning`**: `HFP MONO` pill (`warning` brush); functional mono routing with notice that Windows switched the headset out of A2DP stereo.
7. **`Starting` / `Inactive` / `DeviceError`**: `STARTING`, `OFF`, or `ERROR` pill matching live `SinkRuntimeState`.
8. **`EmptyNoDevices`**: Empty-state banner when Windows reports zero active `eRender` devices (`"No active audio playback devices detected. Connect speakers or headphones."`).
9. **`CaptureError`**: Top-level status banner (`"Capture Error (0x...): Windows audio capture stopped. Click Retry Capture."`) with `[Retry Capture]` button if Windows Audio Service (`Audiosrv`) restarts or capture initialization fails.

### 7.4 Accessibility & Display Contract
- **Keyboard Navigation**: Full `Tab` / `Shift+Tab` traversal across Master Mute -> Profile selector -> each Device Card (Enable checkbox -> Volume slider -> Mute button -> Delay `-`/`+`/bar) -> Settings checkboxes. `Left`/`Right` arrows adjust sliders by `1%` (`1 ms`), `PageUp`/`PageDown` by `10%` (`10 ms`); `Space`/`Enter` toggles buttons/checkboxes; `Ctrl+M` toggles Master Mute; `Esc` hides window to tray.
- **Visible Focus Rings**: 2px high-contrast keyboard focus outline drawn in Direct2D whenever focus moves via keyboard.
- **High Contrast Support (`ThemeKind::HighContrast`)**: Query `SystemParametersInfoW(SPI_GETHIGHCONTRAST)` and handle `WM_THEMECHANGED` / `WM_SYSCOLORCHANGE` to bypass all custom palettes and gradient overrides, reading Windows `GetSysColor` directly (`COLOR_WINDOW`, `COLOR_WINDOWTEXT`, `COLOR_HIGHLIGHT`, `COLOR_HIGHLIGHTTEXT`, `COLOR_BTNFACE`, and `COLOR_GRAYTEXT`).
- **Screen Reader Support (UIA / MSAA)**: Expose `IRawElementProviderSimple` / `IAccessible` names, roles, toggle states, and range values (e.g., `"WH-1000XM5 Stereo Volume, Slider, 100%"`, `"Speakers Realtek Delay Offset, 180 milliseconds"`) so Narrator and NVDA announce every custom Direct2D control accurately.
