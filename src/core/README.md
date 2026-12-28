# `src/core/` — Shared DSP, Lock-Free Rings & Domain Models (Placeholder)

> **Phase 0 Placeholder** — No `.rs` source files exist yet.

## Planned Responsibilities
- **Lock-Free SPSC Ring Buffer**: Pre-allocated per-sink audio ring buffer (`Push` from capture thread, `Pop` from sink render thread).
- **Lock-Free Control Command Queue**: Non-blocking `AddSink`, `RetireSink`, `UpdateGain`, `UpdateDelay`, and `ReclaimRetiredSink` messages.
- **Channel Matrix & Gain Ramp**: Deterministic mono/stereo/surround conversion (`0.5 * (L + R)` for Bluetooth HFP) and click-free gain smoothing.
- **Adaptive Resampler & PI Clock-Drift Controller**: Fractional SRC compensating `±ppm` crystal drift across independent outputs.
- **Delay Line & Subnormal Guards**: Per-sink `0–500 ms` pre-allocated delay ring, denormal flushing, and `NaN`/`Inf` clamping.
- **Configuration & Presets**: Device routing preferences and per-sink settings serialization.
