# Changelog

All notable changes to **Multi-Audio** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Repository foundation bootstrap aligned with `origin/main` (`GPL-3.0` license preserved).
- Root engineering documentation (`README.md`, `CONTRIBUTING.md`, `.gitignore`, `AGENTS.md`).
- Product & technical documentation under `docs/`:
  - Product Requirements Document (`docs/prd/PRD.md`)
  - System Architecture & WASAPI multi-sink design (`docs/architecture/ARCHITECTURE.md`)
  - Verified Windows Toolchain, Plugin & Skill Audit (`docs/architecture/TOOLCHAIN_AUDIT.md`)
  - Architecture Decision Records (`ADR-0001` tech stack, `ADR-0002` GPL-3.0 license, `ADR-0003` real-time audio pipeline)
  - QA & Speaker-less Audio Simulation Strategy (`docs/qa/TEST_STRATEGY.md`)
  - Windows Release & Packaging Process (`docs/release/RELEASE_PROCESS.md`)
- Placeholder directory structure for `src/` (`app`, `audio_engine`, `core`, `ui`) and `tests/` (`unit`, `integration`, `audio_sim`).
- PowerShell helper scripts (`check-env.ps1`, `build.ps1`, `test.ps1`, `package.ps1`) with Phase-0 safety guards.
- GitHub Actions workflow templates (`ci.yml`, `release.yml`) for `windows-latest`.
- Antigravity engineering rules (`.agents/rules/`) and domain-specific skills (`.agents/skills/`).
