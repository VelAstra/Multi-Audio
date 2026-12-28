# QA & Test Strategy — Multi-Audio

## 1. Testing Philosophy

Real-time multi-device audio bugs (clock drift over 30+ minutes, Bluetooth jitter bursts, `AUDCLNT_BUFFERFLAGS_SILENT` state transitions, channel-matrix clipping, and hot-plug race conditions) cannot be caught reliably by ad-hoc manual listening alone—and CI runners (`windows-latest`) have no physical speakers or Bluetooth headsets.

Therefore, Multi-Audio relies on a **speaker-less audio simulation harness** (`tests/audio_sim/`) backed by unit (`tests/unit/`) and integration (`tests/integration/`) tests, complemented by a physical multi-device release matrix.

---

## 2. Test Pyramid

### Level 1: Unit Tests (`tests/unit/`)
- **Lock-Free SPSC Ring Buffer**: Wrap-around boundaries, full/empty behavior, exact frame counts, zero allocations during `push`/`pop`.
- **Channel Matrixing & Gain Ramping**: Mono ↔ Stereo, Stereo → Mono HFP (`0.5 * (L + R)`), 5.1/7.1 → Stereo downmix without clipping, smooth gain ramp preventing zipper noise.
- **Delay Line & Silence/Subnormal Guards**: Exact sample-delay accuracy (`0–500 ms`), subnormal float flushing, `NaN`/`Inf` clamping.
- **Config Serialization**: Backward-compatible persistence and offline-device retention.

### Level 2: Integration Tests (`tests/integration/`)
- **Control Queue & Slot Lifecycle**: Adding/retiring sinks via lock-free command queue without blocking simulated capture blocks.
- **Self-Routing Feedback Guard**: Confirming legacy endpoint-loopback mode rejects routing back to the captured endpoint ID while Win10 20348+ process-exclusion mode allows it.
- **Mock `IMMNotificationClient` State Machine**: Rapid device disable, default-device switch, and A2DP-to-HFP format change transitions.

### Level 3: Speaker-Less Audio Simulation Harness (`tests/audio_sim/`)
Deterministic offline and real-time-clocked simulation tests requiring zero audio hardware:
1. **Synthetic Signal Generators**: Pure sine waves (e.g., 440 Hz / 1 kHz), multi-tone complexes, unit impulse (for exact latency/delay measurement), and log-swept chirps.
2. **Clock-Drift Stress (`±ppm`)**: Virtual sink consumers running at `+150 ppm` and `-200 ppm` relative to capture over simulated multi-hour timelines; assert zero buffer underruns/overflows and PI ratio convergence within tolerance.
3. **Concurrent Bluetooth Jitter Simulation**: Model 2+ virtual BT sinks with bursty packet-drain intervals (e.g., 20–60 ms bursts) alongside a steady 10 ms wired sink; verify adaptive buffer headroom prevents glitches.
4. **Mixed Sample Rate & Profile Mismatch**: Capture 48 kHz stereo while simultaneously feeding 44.1 kHz stereo (A2DP), 96 kHz stereo (USB DAC), and 16 kHz mono (BT HFP); measure spectral purity / THD+N and phase/delay alignment.
5. **Hot-Plug Fault Injection**: Inject `AUDCLNT_E_DEVICE_INVALIDATED` on Sink #2 mid-chirp and assert Sinks #1 and #3 exhibit zero dropped frames or sample discontinuities.
6. **Silence Flag Transitions**: Toggle `AUDCLNT_BUFFERFLAGS_SILENT` on capture and verify downstream fade/zeroing without clicks or denormal CPU spikes.

---

## 3. Physical Hardware Verification Matrix (Pre-Release Manual Gate)

Before tagging a release (`vX.Y.Z`), verify on a physical Windows 10/11 laptop:
- Built-in laptop speakers + USB-C/HDMI audio simultaneously.
- 2+ concurrent Bluetooth A2DP headphones/speakers (e.g., Sony/Apple/JBL) + built-in speakers.
- Intentional Bluetooth power-off / out-of-range disconnect mid-playback and reconnect recovery.
- Bluetooth HFP profile switch (opening Windows Sound Settings Recording tab or voice call) without crashing A2DP sinks.
- 30-minute continuous playback check: RAM `< 20 MB`, CPU `< 2%`, no audible drift/crackling.
- Windows Explorer restart (`taskkill /f /im explorer.exe && start explorer.exe`) to confirm `TaskbarCreated` re-registers the tray icon.

---

## 4. Automated Verification Gates

Run via `.\scripts\test.ps1` and `.github/workflows/ci.yml`:
1. Phase-0 repository structure & PowerShell AST checks (always active).
2. `cargo fmt --check` (once `Cargo.toml` exists).
3. `cargo clippy --all-targets -- -D warnings` (once `Cargo.toml` exists).
4. `cargo test` covering unit, integration, and `audio_sim` suites (once `Cargo.toml` exists).
