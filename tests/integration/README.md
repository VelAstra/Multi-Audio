# `tests/integration/` — Integration Tests (`v0.1.0`)

Executed via `tests/integration.rs` (`cargo test --test integration`).

## Implemented Test Modules
- **`feedback_guard.rs`**: Self-routing loopback feedback guard enforcement when legacy endpoint loopback is active vs Windows 10 `20348+` process-exclusion mode.
- **`pipeline_lifecycle.rs`**: Lock-free control command queue (`AddSink` / `RetireSink` / slot replacement / `drain_for_shutdown`) under concurrent producer/consumer threads.
- **`live_params.rs`**: Atomic parameter propagation (`SetSinkVolume`, `SetSinkMuted`, `SetMasterMute`, `SetSinkDelayMs`) and source sample-rate step-up ring reallocation.
- **`boundary_probes.rs`**: `MAX_SINKS = 16` saturation, adversarial non-finite capture inputs, and extreme decimation stability.
