# `tests/audio_sim/` — Speaker-Less Audio Simulation Harness (Placeholder)

> **Phase 0 Placeholder** — No `.rs` test files exist yet.

## Planned Coverage
- Deterministic synthetic signal generators (sine, multi-tone, unit impulse, swept chirp).
- Multi-hour simulated `±ppm` clock drift across concurrent virtual sinks with zero underruns/overflows.
- Concurrent Bluetooth jitter burst stress (2+ virtual BT sinks + wired sink).
- Mixed sample rate & profile simulation (48 kHz capture → 44.1 kHz A2DP + 96 kHz USB + 16 kHz mono HFP).
- Mid-playback `AUDCLNT_E_DEVICE_INVALIDATED` hot-plug fault injection verifying unaffected sinks stay glitch-free.
- `AUDCLNT_BUFFERFLAGS_SILENT` transition testing without clicks or subnormal spikes.
