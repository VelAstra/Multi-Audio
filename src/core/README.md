# `src/core/` — Shared DSP, Lock-Free Rings & Domain Models (`v0.1.0`)

Pure, platform-agnostic Rust (`zero windows::*` imports) with deterministic zero-allocation audio hot paths.

## Implemented Modules
- **`mod.rs` / `types.rs`**: Core constants (`MAX_VOLUME_PERCENT = 200`, `MAX_DELAY_MS = 500`, `MIN_DB_X10 = -900`), per-sink `SinkTelemetryHandle(Arc<AtomicSinkTelemetry>)`, `AtomicMasterTelemetry`, and `SharedTelemetryTable` (supporting arbitrary `N` sinks without fixed slot limits or ABA reuse), plus `DeviceTransportKind`, `SinkRuntimeState`, `EngineCommand`, and `EngineEvent`.
- **`guard.rs`**: FNV-1a case-insensitive **Self-Routing Feedback Guard** blocking routing back to the captured endpoint in legacy loopback fallback mode.
- **`dsp.rs`**: `ChannelMatrix` (`0.5 * (L + R)` HFP mono, 5.1/7.1 downmix), click-free `GainRamp`, `0–500 ms` `DelayLine`, `MeterBallistics`, `sanitize_sample` (`NaN`/`Inf`/subnormal flush), and smooth `soft_clip`.
- **`resampler.rs`**: `DriftPiController` (EWMA/PI clock-drift tracking) and `WindowedSincResampler` compensating `±ppm` crystal skew across independent devices.
- **`pipeline.rs`**: Intrusive zero-allocation lock-free `CaptureFanOut` (per-sink `rtrb` SPSC push via off-thread-allocated `SinkSlotProducer` nodes, `CaptureControlCmd`, unbounded `pending_retire_head` staging, and off-thread `drain_for_shutdown()` reclamation) and `SinkDspProcessor` (SPSC pop → matrix → SRC → delay → gain/soft-clip → telemetry).
- **`config.rs`**: Schema-versioned `config.json` persistence (`%APPDATA%\Multi-Audio\config.json` or `./config.json` with `portable.flag`), atomic temp-write + rename, `.corrupt` backup recovery, and offline saved device/preset retention.
