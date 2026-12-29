# `tests/audio_sim/` — Speaker-Less Audio Simulation Harness (`v0.1.0`)

Executed via `tests/audio_sim.rs` (`cargo test --test audio_sim`).

## Implemented Harness & Scenarios
- **`alloc_guard.rs`**: Global allocator probe (`assert_zero_allocs`) verifying zero heap allocations across capture fan-out and render DSP hot paths.
- **`generators.rs`**: Deterministic synthetic signal generators (`SineGenerator`, `MultiToneGenerator`, `UnitImpulseGenerator`, `LogChirpGenerator`, `FaultStreamGenerator`).
- **`metrics.rs`**: Spectral purity (THD+N), RMS, sample-step discontinuity, and impulse alignment metrics.
- **`virtual_sinks.rs`**: Virtual render sink consumers with `±ppm` clock-drift and `BurstyBt` radio jitter models.
- **`scenarios.rs`**:
  - Multi-hour / 300s `±350 ppm` clock-drift convergence with zero underruns/overflows.
  - Concurrent Bluetooth jitter burst stress (2+ virtual BT sinks + wired sink + impulse delay alignment).
  - Mixed sample rate & profile simulation (`48 kHz` capture → `44.1 kHz` A2DP + `96 kHz` USB + `16 kHz` mono HFP).
  - Mid-playback `AUDCLNT_E_DEVICE_INVALIDATED` hot-plug fault injection verifying unaffected sinks stay glitch-free.
  - `AUDCLNT_BUFFERFLAGS_SILENT`, `NaN`/`±Inf`, denormal, and rapid mute-ramp transition testing.
