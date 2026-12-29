# `tests/unit/` — Unit Tests (`v0.1.0`)

Executed via `tests/unit.rs` (`cargo test --test unit`).

## Implemented Test Modules
- **`ring_buffer.rs`**: SPSC ring buffer wrap-around, capacity invariants, and zero-allocation push/pop verification.
- **`dsp_tests.rs`**: Channel matrix upmix/downmix (`0.5 * (L + R)` HFP mono, ITU 5.1/7.1 downmix), gain smoothing, delay line (`0–500 ms`), subnormal flushing, and `NaN`/`Inf` clamping.
- **`config_tests.rs`**: Settings/preset serialization, atomic save/reload, `.corrupt` backup handling, and offline-device retention.
- **`telemetry_tests.rs`**: Atomic telemetry snapshots (`RMS`, `Peak`, `drift_ppm_x10`, ring fill).
- **`boundary_probes.rs`**: Boundary/edge-case probes across core DSP and config clamping.
- **`ui_regression_tests.rs`**: UI state, focus traversal, tray menu model, and layout non-overlap regression tests.
