# Multi-Audio Documentation Index

Welcome to the engineering documentation for **Multi-Audio** (`https://github.com/VelAstra/Multi-Audio`).

## Sections

| Document | Purpose |
|---|---|
| [Product Requirements (`prd/PRD.md`)](prd/PRD.md) | User personas, functional scope, multi-BT routing goals, and non-functional budgets |
| [System Architecture (`architecture/ARCHITECTURE.md`)](architecture/ARCHITECTURE.md) | WASAPI capture/render pipeline, SPSC ring buffers, clock-drift SRC, BT A2DP/HFP & hot-plug design |
| [Toolchain & Skill Audit (`architecture/TOOLCHAIN_AUDIT.md`)](architecture/TOOLCHAIN_AUDIT.md) | Verified local Windows toolchain, Antigravity plugins/MCPs, and GitHub skill recommendations |
| [ADR-0001: Technology Stack (`adr/ADR-0001-tech-stack.md`)](adr/ADR-0001-tech-stack.md) | Decision rationale for Rust + `windows-rs` + Win32/Direct2D + WASAPI |
| [ADR-0002: License (`adr/ADR-0002-license-gplv3.md`)](adr/ADR-0002-license-gplv3.md) | Decision rationale for GNU GPL-3.0 and dependency license policy |
| [ADR-0003: Real-Time Audio Pipeline (`adr/ADR-0003-realtime-audio-pipeline.md`)](adr/ADR-0003-realtime-audio-pipeline.md) | Decision rationale for MMCSS, per-sink SPSC rings, PI drift control, and delay lines |
| [QA & Test Strategy (`qa/TEST_STRATEGY.md`)](qa/TEST_STRATEGY.md) | Speaker-less audio simulation harness, fault injection, and physical multi-BT matrix |
| [Release Process (`release/RELEASE_PROCESS.md`)](release/RELEASE_PROCESS.md) | SemVer, Windows `.exe` LTO/strip build, signing readiness, SHA-256, and GitHub Releases |
