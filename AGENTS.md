# Multi-Audio — Repository Engineering Guide (`AGENTS.md`)

## 1. Mission & Product Scope

**Multi-Audio** is a native Windows desktop utility (`.exe`) targeting `https://github.com/VelAstra/Multi-Audio` that routes system audio simultaneously to multiple active output endpoints (for example, built-in laptop speakers, HDMI/DisplayPort/USB audio interfaces, and **2+ concurrent Bluetooth audio devices**) with independent per-sink volume, mute, and latency offset compensation.

### Current Lifecycle Phase
- Multi-Audio **`v0.1.0`** is implemented in Rust (`Cargo.toml`, `build.rs`, `src/`, `tests/`), with native WASAPI multi-sink audio routing, Win32/Direct2D UI, tray management, speaker-less audio simulation QA, and Inno Setup 6 / portable packaging.
- Preserve `LICENSE` (GNU GPL-3.0) verbatim and uphold all real-time audio, WASAPI, and verification invariants on every change.

---

## 2. Chosen Technology Stack & Footprint Budget

Multi-Audio uses the lightest native Windows stack with zero managed runtimes, zero WebView/Chromium overhead, and deterministic real-time audio execution:

- **Language & Target**: Rust (`x86_64-pc-windows-msvc`)
- **Windows API Bindings**: `windows` (`windows-rs`) — direct COM/Win32/WASAPI/MMCSS/Direct2D bindings
- **Audio Engine**: Windows Core Audio (`IMMDeviceEnumerator`, `IMMNotificationClient`, `IAudioClient`, `IAudioCaptureClient`, `IAudioRenderClient`) + MMCSS (`AvSetMmThreadCharacteristicsW` with `"Pro Audio"`)
- **UI & System Tray**: Native Win32 (`Shell_NotifyIconW`, `RegisterWindowMessageW("TaskbarCreated")`) + Direct2D (`ID2D1Factory`) + Per-Monitor V2 DPI manifest
- **Target Footprint**:
  - Portable release `.exe`: **`~0.61 MB`** measured (`LTO` + `+crt-static` + symbol stripping, `< 5 MB` hard ceiling)
  - Tray-idle resident memory: **`~5–15 MB`** (`< 20 MB` ceiling)
  - Cold startup: **< 50 ms**, steady-state CPU: **< 2%**

---

## 3. Licensing Non-Negotiable (`GPL-3.0`)

- The repository license is **GNU General Public License v3.0 (`LICENSE`)**. Preserve `LICENSE` verbatim.
- Every crate or third-party dependency introduced **must** be GPL-3.0-compatible (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`, `MPL-2.0`). Never add proprietary, `GPL-2.0-only`, or incompatible crates.

---

## 4. Non-Negotiable Engineering Rules

All agents and contributors **must** obey the modular rule files under `.agents/rules/`:

1. **[`.agents/rules/01-realtime-audio-safety.md`](.agents/rules/01-realtime-audio-safety.md)**
   - **Zero** heap allocations (`Vec`, `Box`, `String`, `format!`), blocking I/O, mutex/RwLock acquisitions (`Mutex<Vec<Sink>>`, `parking_lot`, `CRITICAL_SECTION`), logging, syscalls, or panics/unwinding across COM/FFI boundaries inside audio capture/render callbacks.
   - **One dedicated pre-allocated lock-free SPSC ring buffer per active sink** + a **lock-free control command queue** so hot-plugged sinks are allocated/initialized and retired/freed strictly off audio threads.
   - Atomic telemetry/parameter snapshots (`Ordering::Relaxed` / `Acquire`-`Release`), MMCSS `"Pro Audio"` thread priority, `AUDCLNT_BUFFERFLAGS_SILENT` handling, subnormal flush, and NaN/Inf/soft-clip guards.

2. **[`.agents/rules/02-wasapi-windows-guidelines.md`](.agents/rules/02-wasapi-windows-guidelines.md)**
   - **`IAudioClient` shared-mode event-driven rendering (`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`)** as the universal baseline (`IAudioClient3` optional only where driver-verified, since it rejects `AUTOCONVERTPCM` and fails on many BT/HDMI drivers).
   - Format negotiation, channel upmix/downmix, explicit sample-rate conversion, and **adaptive EWMA/PI clock-drift compensation** across independent hardware oscillators.
   - Explicit handling of **Bluetooth A2DP stereo** vs **HFP mono/16 kHz** endpoints, per-sink Bluetooth latency offset delay lines, and larger jitter buffering when **2+ concurrent BT sinks** are active.
   - Explicit **self-routing loopback feedback guard** when Windows 10 20348+ `PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE` is unavailable (legacy endpoint loopback fallback).
   - `IMMNotificationClient` hot-plug isolation (per-sink teardown on `AUDCLNT_E_DEVICE_INVALIDATED` without interrupting healthy sinks) and strict **COM MTA (audio threads) vs STA (Win32 UI thread)** separation.

3. **[`.agents/rules/03-git-and-verification-gates.md`](.agents/rules/03-git-and-verification-gates.md)**
   - Conventional Commits (`feat`, `fix`, `docs`, `chore`, `refactor`, `test`, `ci`, `perf`, `build`), clean PR/branch hygiene, **never force-push `main`**, and never push without explicit user authorization.
   - Mandatory verification gates before merge: repository sanity/script checks (`scripts/check-env.ps1`, `scripts/test.ps1`, `scripts/build.ps1`, `scripts/package.ps1`), `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and `cargo build --release --target x86_64-pc-windows-msvc`.

---

## 5. Project-Specific Skills (`.agents/skills/`)

Load the relevant skill before working in its domain:

| Skill | Path | Primary Scope |
|---|---|---|
| `wasapi-audio-engine` | [`.agents/skills/wasapi-audio-engine/SKILL.md`](.agents/skills/wasapi-audio-engine/SKILL.md) | COM MTA/STA isolation, WASAPI enumeration, `IMMNotificationClient`, process/endpoint loopback + feedback guard, multi-sink SPSC rendering, PI clock-drift resampling, A2DP/HFP & BT delay lines |
| `audio-qa-harness` | [`.agents/skills/audio-qa-harness/SKILL.md`](.agents/skills/audio-qa-harness/SKILL.md) | Speaker-less verification: synthetic sine/impulse/chirp generators, `±ppm` clock-drift & BT jitter simulation, underrun/THD+N assertions, `AUDCLNT_E_DEVICE_INVALIDATED` fault injection |
| `windows-exe-packaging` | [`.agents/skills/windows-exe-packaging/SKILL.md`](.agents/skills/windows-exe-packaging/SKILL.md) | MSVC release LTO/strip build, `windows` subsystem, `rc.exe` icon & DPI/UAC manifest embedding, Inno Setup/WiX packaging, Authenticode `signtool.exe`, tray recovery checks |
| `github-release-flow` | [`.agents/skills/github-release-flow/SKILL.md`](.agents/skills/github-release-flow/SKILL.md) | Pre-PR checklist, `windows-latest` CI gates, SemVer tagging, `CHANGELOG.md` release notes, `SHA256SUMS.txt` attestation, GitHub Release publishing |
| `anti-slop-ui-design` | [`.agents/skills/anti-slop-ui-design/SKILL.md`](.agents/skills/anti-slop-ui-design/SKILL.md) | Tactile hardware aesthetic, warm obsidian/alabaster surfaces, molten-orange gradient accent rules, `Consolas` tabular telemetry, and brand mark consistency |

---

## 6. Key Repository References

- Product & Architecture: `docs/prd/PRD.md`, `docs/architecture/ARCHITECTURE.md`, `docs/architecture/TOOLCHAIN_AUDIT.md`
- Decisions: `docs/adr/ADR-0001-tech-stack.md`, `docs/adr/ADR-0002-license-gplv3.md`, `docs/adr/ADR-0003-realtime-audio-pipeline.md`, `docs/adr/ADR-0004-ui-tray-persistence-and-packaging.md`
- Verification & Release: `docs/qa/TEST_STRATEGY.md`, `docs/qa/TEST_REPORT.md`, `docs/qa/REAL_DEVICE_CHECKLIST.md`, `docs/release/RELEASE_PROCESS.md`, `scripts/README.md`
