# Rule 01 — Real-Time Audio Safety (Non-Negotiable)

Applies to all code under `src/audio_engine/`, real-time paths in `src/core/`, and any callback invoked on WASAPI capture, render, or MMCSS audio worker threads.

## 1. Hard Prohibitions on Audio Threads

Inside any audio capture loop, audio render loop, resampler step, delay-line step, or COM audio callback (`IMMNotificationClient` callbacks excluded from audio-buffer processing, though they must still be fast and non-blocking):

1. **Zero Heap Allocations or Deallocations**:
   - Never allocate, grow, clone, or drop `Vec`, `Box`, `String`, `Arc`, `BTreeMap`, `HashMap`, or `format!` on an audio thread.
   - Pre-allocate all ring buffers, scratch resample frames, channel-mixing buffers, and delay lines on the non-audio control thread *before* launching or attaching the sink stream.
2. **Zero Blocking I/O or Syscalls**:
   - Never read/write files, query the Windows Registry, perform network I/O, sleep (`std::thread::sleep`), or invoke `println!` / `eprintln!` / `tracing` / `log` macros that acquire a formatter lock or write to stderr/files.
   - Report diagnostics exclusively via lock-free atomic counters or a bounded lock-free telemetry/log ring buffer drained by a non-audio thread.
3. **Zero Mutex, RwLock, or OS Lock Acquisitions**:
   - Never acquire `std::sync::Mutex`, `std::sync::RwLock`, `parking_lot::*`, `CRITICAL_SECTION`, or `SRWLOCK` on an audio thread — including `Mutex<Vec<Sink>>` over the active sink list.
   - Never perform priority-inverting waits on UI or control threads.
4. **Zero Panics or Unwinding Across COM / FFI Boundaries**:
   - Never `unwrap()`, `expect()`, or index unchecked slices on untrusted driver frame counts or buffer lengths inside audio callbacks.
   - Guard FFI/COM boundaries against unwinding; handle malformed driver parameters (e.g., `frames_available == 0` or `padding > buffer_frames`) gracefully and record an atomic error counter.

## 2. Lock-Free Pipeline Topology

- **Per-Sink Dedicated SPSC Ring Buffer**:
  - Each active output sink owns **one dedicated, pre-allocated lock-free Single-Producer Single-Consumer (SPSC) ring buffer** (producer: capture/fan-out thread; consumer: that sink's dedicated WASAPI render thread).
  - Never share a multi-consumer mutex-guarded queue across sinks.
- **Lock-Free Control Command Queue**:
  - Hot-plugging, activating, or retiring sinks communicates via a bounded lock-free command queue (control thread → capture fan-out thread) using pre-allocated slot handles or pre-built producer endpoints.
  - **Off-Thread Ownership Lifecycle**: All heap allocation (`Box::new`, SPSC buffer allocation, COM client creation) happens on the control thread before handing the producer handle to the fan-out thread. When a sink disconnects or is muted/removed, retire its handle from the active fan-out array first and reclaim/drop its heap memory only on the control thread after confirming the audio thread can no longer access it (e.g., epoch/ack token).

## 3. Atomic Parameters & Telemetry

- Per-sink live parameters (`gain_linear`, `muted`, `target_delay_samples`, `active_flag`) must use lock-free atomics (`AtomicU32` bit-cast `f32`, `AtomicBool`, `AtomicU64`) with `Ordering::Relaxed` for independent scalar parameters or a seqlock/double-buffered snapshot when multiple parameters must update atomically together.
- Smooth gain/mute transitions (`5–15 ms` linear or exponential ramp) inside the audio thread to eliminate zipper noise and clicks.
- Expose per-sink telemetry (`underrun_count`, `overrun_count`, `drift_ppm_scaled`, `buffer_fill_pct`, `last_hresult`) via atomics sampled periodically by the UI thread.

## 4. Thread Scheduling & Signal Hygiene

- **MMCSS Scheduling**: Register every capture and render thread via `AvSetMmThreadCharacteristicsW("Pro Audio")` (storing the `HANDLE` and reverting with `AvRevertMmThreadCharacteristics` on clean exit).
- **`AUDCLNT_BUFFERFLAGS_SILENT`**:
  - On capture: if `flags & AUDCLNT_BUFFERFLAGS_SILENT != 0`, do **not** read uninitialized memory from the capture buffer pointer; push deterministic `0.0_f32` silence frames into downstream SPSC buffers instead.
  - On render: when a sink is muted or starving after ramp-down, pass `AUDCLNT_BUFFERFLAGS_SILENT` to `IAudioRenderClient::ReleaseBuffer` (or zero-fill explicitly when mixing).
- **NaN / Inf / Subnormal & Clipping Guards**:
  - Sanitize incoming and outgoing samples: replace `!sample.is_finite()` with `0.0_f32`.
  - Prevent CPU denormal slowdowns in IIR/resampler/delay filters by enabling FTZ/DAZ on the audio thread (`_MM_SET_FLUSH_ZERO_MODE` / `_MM_SET_DENORMALS_ZERO_MODE`) or flushing `sample.abs() < 1e-24_f32` to `0.0_f32`.
  - Apply a smooth soft-clipper/limiter (`[-1.0, 1.0]`) before final PCM/float output conversion so summed signals or gain boosts never wrap or emit harsh digital full-scale clicks.
