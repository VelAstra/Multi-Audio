---
name: github-release-flow
description: >-
  Manage Multi-Audio pull requests, CI verification gates, semantic versioning, changelog updates, artifact checksums, and GitHub Releases for VelAstra/Multi-Audio. Use when preparing PR checklists, validating .github/workflows/ci.yml and release.yml, cutting a SemVer tag (vX.Y.Z), generating SHA256SUMS.txt, or publishing Windows .exe artifacts via gh release create. Do NOT use for writing WASAPI audio engine code (use wasapi-audio-engine), audio simulation tests (use audio-qa-harness), or Rust/Inno/signtool binary packaging mechanics (use windows-exe-packaging).
license: GPL-3.0
metadata:
  author: VelAstra
  domain: github-ci-cd-releases
  version: "1.0.0"
---

# GitHub PR, CI & Release Flow Skill

## Prerequisites & Mandatory Rules
Before preparing a PR, tag, or release, review:
- [`.agents/rules/03-git-and-verification-gates.md`](../../rules/03-git-and-verification-gates.md)
- [`CONTRIBUTING.md`](../../../CONTRIBUTING.md)
- [`CHANGELOG.md`](../../../CHANGELOG.md)
- [`docs/release/RELEASE_PROCESS.md`](../../../docs/release/RELEASE_PROCESS.md)

## 1. Local Authorization Guard (Non-Negotiable)

- **Never** run `git push`, `git tag` + push, or `gh release create` unless the user has explicitly asked to push or publish.
- During local development, prepare clean local Conventional Commits on `main` (or feature branches) and report `git status` / `git log` so the user can review before pushing.

## 2. Pre-PR Engineering Review Checklist

Verify every item before opening or approving a PR targeting `main`:

| Gate Category | Mandatory Checks |
|---|---|
| **Git & Commit Hygiene** | Branch is rebased/merged cleanly onto `main`; commits follow Conventional Commits (`<type>(<scope>): <summary>`); zero secrets, `.pfx`, `target/`, or `dist/` committed |
| **GPL-3.0 Compliance** | `LICENSE` untouched; any new crates in `Cargo.toml`/`Cargo.lock` use GPL-3.0-compatible licenses (`MIT`, `Apache-2.0`, `BSD-*`, `ISC`, `Zlib`, `MPL-2.0`) |
| **Real-Time Audio Safety** | Audio render/capture callbacks contain zero heap allocations, zero blocking I/O, zero `Mutex`/`RwLock`, zero logging, and zero `unwrap()`/`panic!()` |
| **WASAPI Multi-Device** | `IAudioClient` shared-mode event-driven baseline preserved; self-routing loopback guard intact; per-sink `AUDCLNT_E_DEVICE_INVALIDATED` isolation verified; BT A2DP/HFP & 2+ BT jitter buffering handled |
| **Automated Gates** | Repository sanity checks (`scripts/*.ps1`, `SKILL.md` frontmatter) and `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and release `.exe` (`< 5 MB`) build pass on `windows-latest` |

## 3. CI Workflow Contract (`.github/workflows/ci.yml`)

Ensure CI maintains two clear tiers on `windows-latest`:
1. **Repository Sanity Job (`phase0-sanity`, Always Runs)**:
   - Verifies required directories (`docs/prd`, `docs/architecture`, `docs/adr`, `docs/qa`, `docs/release`, `src`, `tests`, `scripts`, `.github/workflows`) and required root files (`LICENSE`, `README.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `AGENTS.md`).
   - Validates PowerShell AST syntax for all `scripts/*.ps1` files.
   - Validates YAML frontmatter in `.agents/skills/*/SKILL.md` (`name` matches directory, `description <= 1024` chars, `license: GPL-3.0`, quoted `version: "1.0.0"`).
2. **Rust Build & Test Job (`rust-build-and-test`)**:
   - `cargo fmt --check`
   - `cargo clippy --all-targets -- -D warnings`
   - `cargo test` (via `scripts/test.ps1`)
   - `cargo build --release --target x86_64-pc-windows-msvc` and `scripts/package.ps1` (`dist\Multi-Audio.exe < 5 MB` + `SHA256SUMS.txt`)

## 4. Semantic Versioning & Release Execution Flow

Follow `MAJOR.MINOR.PATCH` (`vX.Y.Z`, pre-releases `vX.Y.Z-rc.N`):

1. **Pre-Release Prep (Local, Reviewable)**:
   - Confirm `main` CI is green.
   - Move `CHANGELOG.md` entries from `## [Unreleased]` to `## [X.Y.Z] - YYYY-MM-DD`.
   - Bump `version` in `Cargo.toml` (and `VS_VERSION_INFO` / installer script if applicable).
   - Commit locally: `chore(release): prepare vX.Y.Z`.
2. **Build & Checksum Verification**:
   - Run `.\scripts\test.ps1`, `.\scripts\build.ps1 -Profile release -Target x86_64-pc-windows-msvc`, and `.\scripts\package.ps1 -Target x86_64-pc-windows-msvc`.
   - Verify staged artifacts in `dist/`:
     - `Multi-Audio.exe` and `Multi-Audio-vX.Y.Z-win64-portable.exe` (`< 5 MB`, identical SHA-256)
     - Optional `Multi-Audio-vX.Y.Z-win64-setup.exe` (Inno Setup 6)
     - `SHA256SUMS.txt` generated via `Get-FileHash -Algorithm SHA256` (UTF-8 without BOM) with relative filenames.
3. **Tag & Publish (Only After Explicit User Approval)**:
   - Push `main` and annotated tag `vX.Y.Z` (`git tag -a vX.Y.Z -m "Release vX.Y.Z"`).
   - Let `.github/workflows/release.yml` build, sign (if secrets configured), checksum, and create the GitHub Release, **or** publish via `gh release create vX.Y.Z ... --verify-tag --notes-file ...`.
4. **Post-Release Verification**:
   - Download the published `.exe` asset from GitHub Releases, verify `Get-FileHash` matches `SHA256SUMS.txt`, and confirm release notes accurately reflect `CHANGELOG.md` and GPL-3.0 licensing.
