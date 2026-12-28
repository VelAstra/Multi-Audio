# System Architecture — Multi-Audio

## 1. Architectural Principles

Multi-Audio is structured as a strict separation between:
1. **Real-Time Audio Threads** (`src/audio_engine/`): Deterministic, zero-allocation, lock-free WASAPI capture and per-sink render loops scheduled under Windows MMCSS (`AvSetMmThreadCharacteristicsW("Pro Audio")`).
2. **Non-Real-Time Engine Control Thread** (`src/audio_engine/`): Owns COM device enumeration (`IMMDeviceEnumerator`), hot-plug callbacks (`IMMNotificationClient`), sink allocation/teardown, and configuration updates.
3. **Core DSP & Lock-Free Primitives** (`src/core/`): Pre-allocated Single-Producer Single-Consumer (SPSC) ring buffers, delay lines, channel matrixing, gain ramping, and PI clock-drift adaptive resampler.
4. **Native Win32 / Direct2D UI** (`src/ui/` & `src/app/`): Single-threaded STA UI loop hosting `Shell_NotifyIconW` tray integration and a hardware-accelerated Direct2D control surface.

---

## 2. High-Level Pipeline Topology

```text
  [WASAPI Capture Thread (MTA, MMCSS "Pro Audio")]
    ├── Mode A (Win10 20348+ / Win11): Process Loopback
    │     (AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS:
    │      PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE on self PID)
    └── Mode B (Legacy Fallback): Default Endpoint Loopback
          (Self-Routing Feedback Guard: block sink == captured endpoint)
          │
          ▼  (Captured f32 interleaved frames, silent flag checked)
  [Capture Fan-Out (Zero-Alloc, Lock-Free Snapshot)]
    ├──► [Pre-allocated SPSC Ring #1] ──► [Sink Thread #1: Built-in Speakers]
    ├──► [Pre-allocated SPSC Ring #2] ──► [Sink Thread #2: HDMI / USB DAC]
    ├──► [Pre-allocated SPSC Ring #3] ──► [Sink Thread #3: Bluetooth A2DP #1]
    └──► [Pre-allocated SPSC Ring #4] ──► [Sink Thread #4: Bluetooth HFP/A2DP #2]
                                              ▲
  [Control / Hot-Plug Thread (MTA)] ──────────┘ (Lock-free command queue:
    ├── IMMDeviceEnumerator / IMMNotificationClient   AddSink / RetireSink /
    ├── Allocates & initializes new Sink + SPSC ring   SetGain / SetDelay)
    └── Reclaims & frees retired Sink off-thread
```

---

## 3. Core Invariants & Real-Time Audio Safety

### 3.1 Per-Sink SPSC Ring Buffers & Lock-Free Control Queue
- **Never** share a `Mutex<Vec<Sink>>`, `RwLock`, or `CRITICAL_SECTION` between the capture/render threads and UI/control threads.
- Each active output sink owns **one dedicated, pre-allocated SPSC lock-free ring buffer** (capture thread = sole producer, sink render thread = sole consumer) sized with headroom for Bluetooth jitter.
- Sink additions and removals are coordinated through a **lock-free SPSC/MPSC control command queue**:
  - The **control thread** allocates the `SpscRingBuffer`, initializes `IAudioClient` off-thread, and posts an `AddSink(SinkSlot)` command.
  - The **capture thread** drains control commands at block boundaries using pre-sized fixed-capacity slots (zero heap allocation) and stops writing to retired slots on `RetireSink(id)` before returning ownership back to the control thread for deallocation.

### 3.2 Zero-Panic FFI / COM Boundaries & Callback Hygiene
- All COM / Win32 callbacks and MMCSS thread entrypoints **must not panic or unwind** across FFI boundaries (`catch_unwind` at thread boundaries where needed, error codes converted to typed status events).
- Zero heap allocations (`Vec::push`, `Box::new`, `String`, `format!`), zero blocking I/O, and zero file/console logging on audio callbacks. Telemetry (peak meters, drift ppm, underrun counts) is published via `AtomicU32`/`AtomicU64` snapshots.

### 3.3 `AUDCLNT_BUFFERFLAGS_SILENT` & Subnormal Float Handling
- On capture: when `IAudioCaptureClient::GetBuffer` sets `AUDCLNT_BUFFERFLAGS_SILENT`, write explicit `0.0_f32` frames into downstream rings rather than reading uninitialized driver memory.
- On render: when a sink is muted or its ring underruns, set `AUDCLNT_BUFFERFLAGS_SILENT` (or zero-fill buffer cleanly) and apply a short fade-out/fade-in ramp to prevent audible clicks.
- Flush denormal/subnormal floats (`|x| < 1e-24` -> `0.0` or MXCSR FTZ/DAZ on dedicated audio threads) and clamp output samples (`[-1.0, 1.0]`) to protect DSP and hardware drivers from CPU spikes or harsh clipping.

---

## 4. WASAPI Capture, Loopback Feedback Guard & Rendering Baseline

### 4.1 Capture Strategy & Self-Routing Feedback Guard
- **Primary (Windows 10 Build 20348+ / Windows 11)**: Activate `IAudioClient` via `ActivateAudioInterfaceAsync` with `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` and `PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE` targeting `GetCurrentProcessId()`. This allows Multi-Audio to output to *any* endpoint—including the Windows default endpoint—without echoing its own output.
- **Fallback (Older Windows 10 Builds)**: Use shared-mode endpoint loopback (`AUDCLNT_STREAMFLAGS_LOOPBACK`) on the default `eRender` endpoint. Because this mode captures everything rendered to that endpoint, Multi-Audio **enforces a mandatory Self-Routing Feedback Guard**: the captured endpoint ID is excluded/blocked from the sink routing list (with a clear UI explanation) to prevent runaway acoustic/digital feedback loops.

### 4.2 Universal `IAudioClient` Shared-Mode Event-Driven Rendering
- Use **`IAudioClient` in shared mode with `AUDCLNT_STREAMFLAGS_EVENTCALLBACK`** as the universal rendering baseline across built-in, USB, HDMI, and Bluetooth sinks.
- **Why not `IAudioClient3` everywhere?** `IAudioClient3::InitializeSharedAudioStream` rejects `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM` and fails on many consumer Bluetooth A2DP, HDMI, and USB class drivers that do not support reduced low-latency periods. `IAudioClient3` may be used only as an opt-in optimization when explicitly supported by the endpoint driver and matching mix format.
- Always request `IAudioClient::GetMixFormat`, inspect the negotiated `WAVEFORMATEX` / `WAVEFORMATEXTENSIBLE`, and run software conversion when needed.

---

## 5. Multi-Clock Drift, Resampling, Channel Mixing & Bluetooth Behavior

### 5.1 Independent Hardware Clocks & Adaptive PI Resampling
- Each physical DAC, HDMI display, and Bluetooth radio runs on its own crystal oscillator (`±50 to ±300 ppm` relative drift). Over 30 minutes, even `100 ppm` accumulates `180 ms` of drift—causing underruns or overflows.
- Each sink thread runs an **adaptive Proportional-Integral (PI) clock-drift controller**:
  - Measures ring-buffer fill level relative to a target setpoint (after smoothing jitter with an EWMA).
  - Adjusts a fractional resampling ratio (`1.0 ± Δr`, clamped safely, e.g., `±0.5%`–`±2%`) fed to a high-quality windowed-sinc/polyphase resampler (e.g., `rubato`-style algorithm or deterministic linear/cubic/sinc kernel) so buffer fill stays centered without audible pitch wobble.

### 5.2 Sample-Rate Conversion & Channel Upmix / Downmix
- Perform deterministic channel matrixing before/after SRC:
  - **Mono → Stereo**: Equal-power or `0.707` / `1.0` dual-mono replication depending on format convention.
  - **Stereo → Mono (Bluetooth HFP)**: `0.5 * (L + R)` sum to prevent +6 dB clipping.
  - **5.1 / 7.1 → Stereo**: ITU-R BS.775 downmix (`L' = L + 0.7071*C + 0.7071*Ls`, etc.) normalized against overload.
  - **Stereo → Surround**: Front L/R pass-through with zeroed center/LFE/surround channels unless configured otherwise.

### 5.3 Bluetooth A2DP Stereo vs HFP Mono/16 kHz & Concurrent BT Jitter
- **Profile Detection**: Inspect endpoint properties (`PKEY_AudioEndpoint_FormFactor`, mix format channel count & sample rate):
  - **A2DP (Stereo, 44.1 / 48 kHz)**: High quality, typical wireless transport latency `120–250 ms`, packetized jitter bursts.
  - **HFP / Hands-Free (Mono, 8 / 16 kHz)**: Low-bandwidth voice profile triggered when a headset microphone is active; display an explicit badge/warning in UI and resample/downmix cleanly to 16 kHz mono without starving A2DP sinks.
- **Concurrent Bluetooth Jitter Buffering**: When **2 or more Bluetooth sinks** share the host BT radio (ACL time-division scheduling), HCI packet bursts increase significantly. Multi-Audio automatically scales target ring buffer headroom and initial pre-roll (e.g., from ~40 ms wired baseline to ~80–120 ms for BT sinks, and higher when 2+ BT sinks are active) while preserving user-adjustable per-sink delay lines (`0–500 ms`) for A/V or multi-speaker alignment.

---

## 6. Hot-Plug State Machine & COM Threading

- **COM Apartment Isolation**:
  - UI Thread: `COINIT_APARTMENTTHREADED` (STA) for Win32 `Shell_NotifyIconW`, Direct2D, and future file/shell dialogs.
  - Engine Control & Audio Threads: `COINIT_MULTITHREADED` (MTA). Never pass raw `IAudioClient` pointers across threads without proper MTA ownership or marshaling.
- **`IMMNotificationClient` Resilience**:
  - Windows invokes `IMMNotificationClient` callbacks on system RPC/MTA threads. Callbacks must immediately push lightweight device-event messages onto the control thread's queue and return `S_OK`.
  - On `AUDCLNT_E_DEVICE_INVALIDATED` or `OnDeviceStateChanged` (`!= DEVICE_STATE_ACTIVE`), only the affected sink transitions to `Retiring` -> `Disconnected` (with optional auto-reconnect when the device returns). All other active sinks continue rendering uninterrupted.

---

## 7. Footprint & Technology Stack Summary

Chosen stack: **Rust (`x86_64-pc-windows-msvc`) + `windows` (`windows-rs`) + Win32 / Direct2D + WASAPI**.
- **Binary size**: ~1.5–3.5 MB (`opt-level = "z"` or `"s"`/`3` tuned for size+DSP, LTO, `strip = "symbols"`, `windows` subsystem).
- **Idle RAM**: ~6–15 MB.
- **Startup**: < 50 ms.
See [`ADR-0001`](../adr/ADR-0001-tech-stack.md) for the full comparative matrix.
