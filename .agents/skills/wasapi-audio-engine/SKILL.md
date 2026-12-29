---
name: wasapi-audio-engine
description: >-
  Architect, implement, and debug Multi-Audio's real-time Windows WASAPI audio engine in Rust using windows-rs. Use when working on COM MTA/STA isolation, IMMDeviceEnumerator endpoint discovery, IMMNotificationClient hot-plugging, Windows 10 20348+ process loopback vs legacy endpoint loopback with self-routing feedback guard, shared-mode event-driven multi-sink rendering, MMCSS Pro Audio threads, per-sink SPSC ring buffers, adaptive EWMA/PI clock-drift resampling, channel upmix/downmix, or Bluetooth A2DP/HFP latency offset and jitter buffering. Do NOT use for speaker-less simulation test harnesses (use audio-qa-harness), release EXE packaging (use windows-exe-packaging), or GitHub release automation (use github-release-flow).
license: GPL-3.0
metadata:
  author: VelAstra
  domain: windows-wasapi-realtime-audio
  version: "1.0.0"
---

# WASAPI Multi-Device Audio Engine Skill

## Prerequisites & Mandatory Rules
Before editing or designing any component in `src/audio_engine/` or `src/core/`, load and obey:
- [`.agents/rules/01-realtime-audio-safety.md`](../../rules/01-realtime-audio-safety.md)
- [`.agents/rules/02-wasapi-windows-guidelines.md`](../../rules/02-wasapi-windows-guidelines.md)

## 1. COM Apartment & Thread Topology

| Thread Role | COM Apartment | Scheduling Priority | Permitted Operations | Forbidden Operations |
|---|---|---|---|---|
| **UI / Tray Thread** | `COINIT_APARTMENTTHREADED` (STA) | Normal UI | `Shell_NotifyIconW`, Direct2D paint, atomic telemetry reads, enqueue commands | Holding WASAPI COM pointers, blocking on audio threads |
| **Control / Device Manager** | `COINIT_MULTITHREADED` (MTA) | Normal | `IMMDeviceEnumerator`, `IMMNotificationClient`, pre-allocate SPSC ring buffers & scratch buffers, activate `IAudioClient`, reclaim retired sink memory | Running DSP sample loops |
| **Capture / Fan-Out Thread** | `COINIT_MULTITHREADED` (MTA) | MMCSS `"Pro Audio"` | Read `IAudioCaptureClient`, handle `AUDCLNT_BUFFERFLAGS_SILENT`, apply delay-line/fan-out to active per-sink SPSC producers, poll lock-free command queue | Heap alloc/free, `Mutex`/`RwLock`, logging, panics |
| **Per-Sink Render Thread (1 per sink)** | `COINIT_MULTITHREADED` (MTA) | MMCSS `"Pro Audio"` | Wait on `IAudioClient` event handle, read SPSC consumer, run PI adaptive resampler + channel map + soft-clip, `IAudioRenderClient::ReleaseBuffer`, expose atomics | Heap alloc/free, `Mutex`/`RwLock`, touching other sinks, panics |

### Initialization & Teardown Pattern
1. On every audio/control thread, call `CoInitializeEx(None, COINIT_MULTITHREADED)` via an RAII guard that calls `CoUninitialize()` on scope drop.
2. Enable hardware denormal flushing on capture and render threads (SSE MXCSR `FTZ` + `DAZ`) before entering the event loop.
3. Call `AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_index)` once per audio thread; revert via `AvRevertMmThreadCharacteristics` on thread exit.

## 2. Endpoint Discovery & Profile Classification

Use `CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)` on the MTA control thread:
1. Enumerate active render endpoints with `EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)`.
2. Read `PKEY_Device_FriendlyName`, endpoint ID (`GetId`), form factor (`PKEY_AudioEndpoint_FormFactor`), and container/bus hints.
3. Classify each endpoint for adaptive defaults:

| Endpoint Class | Detection Hints | Channel / Rate Typical | Initial Jitter Target | Default Delay Offset |
|---|---|---|---|---|
| **Built-in / Wired HDA** | Speakers / Headphones / LineOut | 2ch–7.1ch, 48 kHz | 20–30 ms | User-configured (e.g. matches BT when paired) |
| **USB DAC / HDMI / DP** | USB / DisplayPort / HDMI form factor | 2ch–8ch, 44.1–192 kHz | 25–40 ms | 0 ms (or tuned) |
| **Bluetooth A2DP** | `RemoteAudio` / `"Stereo"` friendly name, 44.1/48 kHz 2ch | 2ch, 44.1 or 48 kHz | **80–160 ms** (scale up if 2+ BT active) | 0 ms (reference anchor for wired delay) |
| **Bluetooth HFP** | `"Hands-Free AG Audio"` / `Headset`, 1ch 8/16 kHz | **1ch, 16 kHz** (or 8 kHz) | **80–140 ms** | Surface HFP bandwidth warning in telemetry |

## 3. Loopback Capture & Self-Routing Feedback Guard

Follow this decision table when initializing system audio capture:

| Windows Capability | Capture Activation Path | Feedback Exclusion |
|---|---|---|
| **Win 10 Build 20348+ / Win 11** | `ActivateAudioInterfaceAsync` with `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` and `AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS` (`PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE`, `TargetProcessId = GetCurrentProcessId()`) | OS audio mixer excludes Multi-Audio's own render streams automatically |
| **Fallback (Older Win 10 / Activation Denied)** | Activate default render `IMMDevice` + `IAudioClient::Initialize(..., AUDCLNT_STREAMFLAGS_LOOPBACK, ...)` | **MANDATORY GUARD**: Record captured endpoint ID; control thread & command validator **must refuse** activating that endpoint ID as a render sink and auto-mute/eject it if it becomes the default render endpoint |

### Capture Loop Safety Rules
- Read `IAudioCaptureClient::GetNextPacketSize` and `GetBuffer(&mut ptr, &mut num_frames, &mut flags, ...)`.
- If `flags & AUDCLNT_BUFFERFLAGS_SILENT != 0` or `ptr.is_null()`, ignore `ptr` completely and push `num_frames` of `0.0_f32` silence (after checking `num_frames > 0`).
- Always call `ReleaseBuffer(num_frames)` even if downstream SPSC rings are full (track overruns via `AtomicU64` instead of stalling capture).
- Sanitize `!sample.is_finite()` to `0.0_f32` before writing into downstream rings.

## 4. Lock-Free Multi-Sink Fan-Out & Lifecycle

Never hold `Mutex<Vec<Sink>>` in the capture loop. Use a **two-channel lock-free architecture**:
1. **Control Command Queue (Control → Capture)**:
   - When adding a sink, the control thread allocates the sink's SPSC ring buffer (`rtrb`), delay line, resampler scratch buffer, `SinkTelemetryHandle(Arc<AtomicSinkTelemetry>)`, and intrusive `Box<SinkSlotInner>` (`SinkSlotProducer`) **before** enqueueing `CaptureControlCmd::AddSink(producer)` through a FIFO `pending_fanout_cmds` staging queue into a `256`-slot `rtrb` command ring.
   - The capture thread pops commands at the top of each capture quantum and links the pre-allocated `Box<SinkSlotInner>` into an unbounded intrusive lock-free list (`CaptureFanOut::active_head`) with zero heap allocations, zero deallocations, and zero panics—supporting arbitrarily many (`N`) simultaneous sinks.
2. **Retirement Handshake (Capture → Control)**:
   - On `RetireSink { slot_id }`, the capture thread unlinks the node from `active_head` and pushes it onto the lock-free `retired_tx` `rtrb` queue (falling back to an O(1) intrusive `pending_retire_head` list if `retired_tx` is temporarily full, flushed on subsequent quanta).
   - The MTA control thread drains `retired_rx` (and calls `drain_for_shutdown()` after the capture thread exits) and holds `SinkTelemetryHandle` clones across render-thread `join()` so all `Box` and final `Arc` drops happen strictly off audio threads.
3. **Per-Sink Render Thread**:
   - Uses `IAudioClient::Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, buffer_duration, 0, mix_format, None)`.
   - Never require `IAudioClient3::InitializeSharedAudioStream` as the primary path (it rejects `AUTOCONVERTPCM` and fails on many BT/HDMI drivers).
   - Waits on `WaitForMultipleObjects([audio_event, stop_event], ...)` with a bounded timeout (e.g. `200 ms`) to detect stalled drivers cleanly.

## 5. Adaptive Clock-Drift Resampling, Channel Mapping & Delay Lines

1. **Per-Sink Latency Offset Delay Line**:
   - Pre-allocate a circular delay buffer sized for `MAX_DELAY_MS` (e.g. `500 ms * max_sample_rate * channels`) on the control thread.
   - Read `target_delay_samples` atomically; crossfade or slew delay changes smoothly to avoid clicks.
2. **EWMA / PI Clock-Drift Controller**:
   - On each render quantum, compute ring-buffer fill error:
     `err = (ring_len as f64 - target_fill as f64) / (target_fill as f64)`
   - Filter `err` with a slow EWMA (`tau ~ 1.0–3.0 s`) + tiny integral term so transient Windows scheduler jitter or BT radio bursts do **not** cause audible pitch modulation.
   - Compute fractional resample step:
     `ratio = (src_rate / dst_rate) * (1.0 + clamp(kp * err_ewma + ki * err_int, -0.005, 0.005))`
   - Perform cubic/sinc interpolation (or `rubato` pre-allocated fixed-buffer resampler) using strictly pre-allocated scratch buffers.
3. **Channel Mapping & Output Protection**:
   - Stereo → Mono (HFP): `0.5 * (L + R)`.
   - Mono → Stereo: `L = M, R = M`.
   - Stereo → Multichannel (5.1/7.1): route `FL=L, FR=R` (and optional subtle `FC/LFE` policy only if configured; default clean 2.0 stereo pair on front L/R to preserve imaging).
   - Flush denormals (`abs < 1e-24 => 0.0`), sanitize non-finite values, apply smooth gain ramp, and apply soft-clip (`tanh` / knee limiter) before converting `f32` → `i16`/`i24`/`i32` if the mix format is integer PCM.

## 6. Hot-Plug Isolation (`IMMNotificationClient`)

- Implement `IMMNotificationClient` in MTA; forward device state/default-device notifications as lightweight events over a bounded channel to the control thread (never block inside COM notification callbacks).
- On `AUDCLNT_E_DEVICE_INVALIDATED` or `AUDCLNT_E_ENDPOINT_CREATE_FAILED` in a sink's render thread:
  1. Exit **only** that sink's render loop cleanly and close its `IAudioClient` / event handle.
  2. Set the sink's atomic state to `Disconnected`.
  3. Notify the control thread to retire the SPSC producer and keep all other active sinks running uninterrupted.
  4. Re-attach automatically with exponential backoff (`250 ms → 500 ms → 1 s → 2 s`, capped) if `OnDeviceStateChanged` reports `DEVICE_STATE_ACTIVE`.

## 7. Anti-Patterns Checklist (Reject Immediately)

- [ ] `Mutex`, `RwLock`, or `Vec::push` inside capture or render loops.
- [ ] `println!` / `tracing::info!` / `format!` inside audio callbacks.
- [ ] Single shared ring buffer across multiple output sinks.
- [ ] `IAudioClient3` mandated for Bluetooth or HDMI endpoints.
- [ ] Unchecked `unwrap()` on `GetBuffer` / `GetCurrentPadding` counts.
- [ ] Legacy loopback permitted to route back into the captured endpoint.
- [ ] One disconnected Bluetooth headset tearing down wired or secondary BT sinks.
