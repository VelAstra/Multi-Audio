# `tests/` — Test Pyramid & Simulation Harnesses (Phase 0 Placeholder)

> **Phase 0 Notice**: This directory contains **placeholder structure only** (`README.md` and `.gitkeep` files). No `.rs` test implementations exist yet.

## Suites

| Directory | Scope | Hardware Required? |
|---|---|---|
| [`unit/`](unit/README.md) | SPSC ring buffer, channel matrix, gain ramp, delay line, PI controller, config | No |
| [`integration/`](integration/README.md) | Control queue slot lifecycle, feedback-loop guard, mock `IMMNotificationClient` state machine | No |
| [`audio_sim/`](audio_sim/README.md) | Speaker-less audio simulation (sine/impulse/chirp, `±ppm` drift, BT jitter bursts, hot-plug fault injection) | No |

See [`docs/qa/TEST_STRATEGY.md`](../docs/qa/TEST_STRATEGY.md) and `.agents/skills/audio-qa-harness/SKILL.md` for full procedures.
