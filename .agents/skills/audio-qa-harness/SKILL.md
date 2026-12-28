---
name: audio-qa-harness
description: >-
  Design and execute speaker-less automated QA verification for Multi-Audio's DSP, ring-buffer, resampling, clock-drift, and hot-plug isolation logic. Use when building or running synthetic audio signal generators (sine, multi-tone, unit impulse, chirp), simulated clock-drift (+/- ppm) virtual sinks, Bluetooth jitter burst models, A2DP/HFP format mismatch tests, AUDCLNT_BUFFERFLAGS_SILENT checks, or fault-injection tests for AUDCLNT_E_DEVICE_INVALIDATED without physical hardware speakers. Do NOT use for live WASAPI COM activation code (use wasapi-audio-engine), EXE/installer packaging (use windows-exe-packaging), or GitHub release management (use github-release-flow).
license: GPL-3.0
metadata:
  author: VelAstra
  domain: speakerless-audio-qa-simulation
  version: "1.0.0"
---

# Speaker-Less Audio QA & Simulation Harness Skill

## Prerequisites & Mandatory Rules
Before editing or adding tests under `tests/unit/`, `tests/integration/`, or `tests/audio_sim/`, load:
- [`.agents/rules/01-realtime-audio-safety.md`](../../rules/01-realtime-audio-safety.md)
- [`.agents/rules/02-wasapi-windows-guidelines.md`](../../rules/02-wasapi-windows-guidelines.md)
- [`.agents/rules/03-git-and-verification-gates.md`](../../rules/03-git-and-verification-gates.md)

## 1. Test Pyramid & Hardware Independence

Physical speakers and Bluetooth headsets cannot run inside headless CI (`windows-latest` runners lack audio hardware). Every core DSP, synchronization, and fault-isolation invariant **must** be provable deterministically in `tests/audio_sim/` using abstract `CaptureSource` and `RenderSink` traits / mock clock harnesses.

| Test Layer | Location | Execution Environment | Pass Criteria |
|---|---|---|---|
| **Unit** | `tests/unit/` | Headless CI & local | SPSC ring invariants, channel matrices, delay-line bounds, NaN/Inf/subnormal sanitization, soft-clipper bounds |
| **Integration** | `tests/integration/` | Headless CI & local | Control command queue add/retire lifecycle, self-routing feedback guard rejection, `IMMNotificationClient` state machine |
| **Audio Simulation** | `tests/audio_sim/` | Headless CI & local (deterministic virtual time) | Zero underruns under steady state, bounded drift convergence (`±500 ppm`), BT jitter absorption, zero collateral glitches on sink disconnect |
| **Hardware Smoke** | Manual / local Windows | Built-in + USB/HDMI + 2 BT sinks | Audible lip-sync delay alignment, clean A2DP/HFP behavior, physical BT power-off recovery |

## 2. Deterministic Synthetic Signal Generators

Implement zero-allocation deterministic generators in the simulation harness:

1. **Pure Sine / Multi-Tone Generator** (`1 kHz` reference + optional `440 Hz + 5 kHz` IMD pair):
   - Verifies phase continuity across buffer boundaries, resampler fidelity, and absence of clicks/dropouts.
   - Compute frame-to-frame derivative or Goertzel/DFT SNR & THD+N on captured virtual sink output; assert `THD+N` stays below resampler threshold (e.g., `< -70 dB` for 48→44.1 kHz).
2. **Unit Impulse / Step Sequence**:
   - Measures exact end-to-end sample latency and verifies per-sink Bluetooth latency offset delay lines (`±1 sample` accuracy after resampling).
3. **Logarithmic Swept Chirp (`20 Hz – 20 kHz`)**:
   - Detects aliasing fold-back during downsampling (e.g., `48 kHz → 16 kHz` HFP mono) and validates anti-aliasing filter attenuation.
4. **Silence & Adversarial Float Stream**:
   - Alternates `AUDCLNT_BUFFERFLAGS_SILENT` chunks, `f32::NAN`, `f32::INFINITY`, `-0.0`, and subnormals (`1e-38_f32`) to prove output stays strictly finite (`is_finite()`), zeroed on silence, and free of NaN propagation.

## 3. Virtual Sink & Fault-Injection Scenarios

Run every scenario deterministically with fixed seeds (zero wall-clock `sleep` flakiness):

| Scenario ID | Simulated Condition | Target Duration | Required Assertions |
|---|---|---|---|
| **SIM-01: Steady Multi-Rate** | 1 capture (`48 kHz, 2ch`) → 3 virtual sinks (`48 kHz 2ch`, `44.1 kHz 2ch`, `16 kHz 1ch` HFP) | 60 s virtual audio | `underruns == 0`, `overruns == 0`, HFP mono energy equals `(L+R)*0.5`, output strictly finite |
| **SIM-02: Crystal Clock Drift** | Sink A at `+350 ppm`, Sink B at `-350 ppm`, Sink C at `0 ppm` | 300 s virtual audio | PI controller converges fill error within `±5%` of target watermark; zero underruns/overruns; slew rate smoothly bounded |
| **SIM-03: 2+ Concurrent BT Jitter** | 2 virtual A2DP sinks consuming in bursty `0–60 ms` stalled/double-drain quanta + 1 wired sink | 120 s virtual audio | Automatic larger BT jitter cushion absorbs bursts with `0` underruns; wired sink delay line aligns output impulse within `<= 2 ms` of BT sinks |
| **SIM-04: Hot-Plug Fault Injection** | Sink 2 returns `AUDCLNT_E_DEVICE_INVALIDATED` at `t = 10 s`, reconnects at `t = 15 s` | 30 s virtual audio | Sink 1 & Sink 3 experience **0** dropped frames and **0** phase discontinuities; Sink 2 transitions `Active → Disconnected → Active` and resumes cleanly |
| **SIM-05: Self-Routing Feedback Guard** | Legacy endpoint-loopback mode attempts to add captured endpoint ID as render sink | Immediate | Control validator rejects activation (`SelfRoutingLoopbackForbidden`); no feedback loop forms |
| **SIM-06: Gain/Mute Ramp & Overdrive** | Rapid mute toggle + `2.0x` gain sum across full-scale sine | 5 s virtual audio | Output stays clamped within `[-1.0, 1.0]`; max sample-to-sample step satisfies anti-click ramp threshold |

## 4. Real-Time Allocation & Lock Audit in Tests

- Provide an optional global-allocator hook or thread-local allocation counter in test builds to assert **zero heap allocations** occur during `process_capture_quantum()` and `process_render_quantum()` across `SIM-01`..`SIM-06`.
- Verify zero `panic!` unwinds when fed `num_frames == 0`, oversized padding, or corrupted buffer flags.

## 5. Verification Checklist Before Merging Audio Changes

- [ ] All tests run deterministically via virtual time (no `thread::sleep` timing races).
- [ ] `SIM-01` through `SIM-06` pass on `cargo test` without physical audio hardware.
- [ ] Allocation-counter assertion confirms `0` allocations on hot render/capture paths.
- [ ] Resampled sine output passes phase-continuity and THD+N thresholds.
- [ ] Fault-injection confirms healthy sinks never glitch when a peer sink invalidates.
