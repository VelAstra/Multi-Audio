# `tests/` — Test Pyramid & Simulation Harnesses (`v0.1.0`)

All test suites run deterministically via `.\scripts\test.ps1` (`cargo test`) without physical audio hardware or speakers.

## Suites

| Entry / Directory | Scope | Hardware Required? |
|---|---|---|
| [`unit.rs`](unit.rs) / [`unit/`](unit/README.md) | SPSC ring buffer, channel matrix, gain ramp, delay line, PI controller, config, UI/layout regressions | No |
| [`integration.rs`](integration.rs) / [`integration/`](integration/README.md) | Control queue slot lifecycle, feedback-loop guard, live atomic parameters, rate step-ups & saturation probes | No |
| [`audio_sim.rs`](audio_sim.rs) / [`audio_sim/`](audio_sim/README.md) | Speaker-less audio simulation (zero-alloc audit, sine/impulse/chirp, `±ppm` drift, BT jitter bursts, hot-plug fault injection) | No |

See [`docs/qa/TEST_STRATEGY.md`](../docs/qa/TEST_STRATEGY.md), [`docs/qa/TEST_REPORT.md`](../docs/qa/TEST_REPORT.md), and [`.agents/skills/audio-qa-harness/SKILL.md`](../.agents/skills/audio-qa-harness/SKILL.md) for full procedures.
