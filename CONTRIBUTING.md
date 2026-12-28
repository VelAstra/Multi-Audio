# Contributing to Multi-Audio

Thank you for contributing to **Multi-Audio**! Please read `AGENTS.md`, `.agents/rules/`, and this guide before opening a pull request.

---

## 1. Development Workflow & Branching

- Create feature/fix branches off `main` (e.g., `feat/wasapi-loopback-capture`, `fix/bt-hfp-resampler`).
- Never force-push to `main` or commit directly to protected branches once active development begins.
- Keep pull requests focused, small, and linked to an issue or ADR when introducing architectural changes.

---

## 2. Conventional Commits

All commit messages must follow [Conventional Commits](https://www.conventionalcommits.org/):

```text
<type>(<optional-scope>): <imperative summary>
```

Allowed types:
- `feat`: New user-facing or engine capability
- `fix`: Bug fix (audio glitch, hot-plug crash, UI issue, etc.)
- `perf`: Latency, CPU, memory, or binary-size optimization
- `refactor`: Internal code restructuring with no behavior change
- `docs`: Documentation, ADRs, PRD, QA/release guides
- `test`: Unit, integration, or speaker-less audio simulation tests
- `build` / `ci`: Build scripts, Cargo config, packaging, GitHub Actions
- `chore`: Repository maintenance, rules/skills updates

Examples:
- `feat(audio): add per-sink PI clock-drift resampler`
- `fix(wasapi): isolate AUDCLNT_E_DEVICE_INVALIDATED teardown per sink`
- `docs(adr): document GPL-3.0 dependency compatibility rules`

---

## 3. Real-Time Audio Engineering Bar

Any PR touching `src/audio_engine/` or `src/core/` **must** uphold our real-time audio invariants (`.agents/rules/01-realtime-audio-safety.md` and `.agents/rules/02-wasapi-windows-guidelines.md`):

- **Zero heap allocations** (`Vec::push`, `Box`, `String`, `format!`) on audio capture/render threads.
- **Zero blocking I/O or OS locks** (`Mutex`, `RwLock`, `CRITICAL_SECTION`, file/console logging, syscalls) on audio callbacks.
- **One dedicated pre-allocated SPSC lock-free ring buffer per active sink**, paired with a lock-free control command queue for off-thread sink creation/retirement.
- **Zero panics/unwinding** across COM or Win32 FFI boundaries.
- **Self-routing feedback guard** active whenever legacy endpoint loopback is used instead of Windows 10 20348+ process exclusion loopback.
- **Speaker-less QA tests** covering any new resampling, drift, mixing, or hot-plug state-machine logic.

---

## 4. License & Dependency Hygiene (GPL-3.0)

Multi-Audio is licensed under **GNU General Public License v3.0 (`GPL-3.0`)**.
- All new Rust crates or C/Win32 libraries **must** use a GPL-3.0-compatible license (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`, `MPL-2.0`, or `GPL-3.0`).
- Reject dependencies with GPL-3.0-incompatible terms (e.g., proprietary SDKs, GPL-2.0-only, SSPL, Commons Clause).
- Minimize crate count to protect binary size (`< 5 MB`) and cold-start speed (`< 50 ms`).

---

## 5. Mandatory Verification Gates

Before pushing a branch or marking a PR ready for review, run:

```powershell
.\scripts\test.ps1
.\scripts\build.ps1
```

Once `Cargo.toml` is introduced in Phase 1, these scripts enforce:
1. `cargo fmt --check`
2. `cargo clippy --all-targets -- -D warnings`
3. `cargo test` (unit, integration, and speaker-less audio simulation harness)
4. `cargo build --release --target x86_64-pc-windows-msvc`
