# ADR-0003: Real-Time Audio Pipeline, Clock-Drift & Bluetooth Architecture

- **Status**: Accepted
- **Date**: 2026-12-28
- **Deciders**: VelAstra / Multi-Audio Architecture Bootstrap

---

## Context

Multi-Audio must capture live system audio and stream it simultaneously to heterogeneous outputs (built-in DAC, HDMI/DisplayPort, USB DAC, and **2+ concurrent Bluetooth A2DP/HFP devices**). Each output runs on an independent hardware clock, exhibits different transport latency (5 ms wired vs 150–250 ms Bluetooth), and can hot-plug or disconnect mid-playback.

---

## Decisions

1. **MMCSS Thread Priority & COM Isolation**:
   - Capture and per-sink render threads initialize COM as **MTA** (`COINIT_MULTITHREADED`) and register with Windows Multimedia Class Scheduler Service (`AvSetMmThreadCharacteristicsW("Pro Audio")`).
   - UI runs on an isolated **STA** (`COINIT_APARTMENTTHREADED`) thread.
2. **One Pre-Allocated SPSC Ring Buffer per Active Sink + Intrusive Lock-Free Control Queue (Arbitrary `N` Sinks)**:
   - Capture never acquires a `Mutex`, iterates a locked `Vec<Sink>`, or imposes an artificial fixed sink slot cap (`MAX_SINKS`).
   - Control/hot-plug thread allocates each sink's `SpscRingBuffer`, `SinkTelemetryHandle`, and intrusive `Box<SinkSlotInner>` (`SinkSlotProducer`) and initializes `IAudioClient` off-thread, then enqueues `AddSink` / `RetireSink { slot_id }` messages through a FIFO staging queue into a lock-free `rtrb` command ring (`FANOUT_RING_CAP = 256`).
   - Capture links/unlinks `Box<SinkSlotInner>` nodes in place with zero heap allocations, zero deallocations, and zero panics, pushing retired nodes to `retired_tx` (or an O(1) intrusive `pending_retire_head` list if `retired_tx` is temporarily full).
   - Retired sinks and `SinkTelemetryHandle`s are reclaimed and freed exclusively on the control thread (`retired_rx` + `drain_for_shutdown()`).
3. **Universal `IAudioClient` Shared-Mode Event-Driven Baseline**:
   - Renderers use `IAudioClient` shared mode with `AUDCLNT_STREAMFLAGS_EVENTCALLBACK`.
   - `IAudioClient3` is **not** used unconditionally because it rejects `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM` and fails on many Bluetooth/HDMI audio drivers.
4. **Loopback Capture & Self-Routing Feedback Guard**:
   - Prefer Win10 (Build 20348+) `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` with `PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE` on Multi-Audio's own PID.
   - On legacy builds using default-endpoint loopback, block the captured endpoint from the selectable output sink list to prevent feedback loops.
5. **Adaptive PI Clock-Drift Resampling & Channel Matrixing**:
   - Each sink tracks smoothed ring-buffer fill level and feeds a clamped PI controller adjusting a fractional resampling ratio (`1.0 ± Δr`), handling both nominal rate differences (44.1 / 48 / 96 / 16 kHz HFP) and oscillator drift (`±ppm`).
   - Explicit channel upmix/downmix (including `0.5 * (L + R)` stereo-to-mono for Bluetooth HFP) runs deterministically.
6. **Bluetooth Jitter Headroom & Per-Sink Delay Lines**:
   - Scale ring-buffer headroom when 2+ Bluetooth sinks are active concurrently to absorb ACL packet bursts.
   - Provide a per-sink pre-allocated delay line (`0–500 ms`) so wired speakers can be delayed to align with Bluetooth A2DP latency.
7. **Silence & Subnormal Hygiene**:
   - Honor `AUDCLNT_BUFFERFLAGS_SILENT` on both capture and render, flush subnormal floats (`|x| < 1e-24` / FTZ+DAZ), clamp output samples, and never panic across COM/FFI boundaries.

---

## Consequences

- Multi-sink routing scales cleanly to arbitrarily many (`N`) connected output endpoints while remaining glitch-free even when one Bluetooth headset powers off (`AUDCLNT_E_DEVICE_INVALIDATED`) or switches between A2DP and HFP.
- Memory footprint remains bounded per active sink and deterministic on audio threads because all audio-path buffers and intrusive fan-out nodes are pre-allocated off-thread on sink creation.
- Requires dedicated speaker-less simulation tests (`tests/audio_sim/`) to validate PI drift stability, `> 16`-sink zero-allocation scaling, and hot-plug slot reclamation before hardware testing.
