# Rule 03 — Git Workflow, Licensing & Verification Gates

Applies to all commits, branches, pull requests, dependency additions, scripts, and CI checks in `VelAstra/Multi-Audio`.

## 1. Git Branching & Commit Hygiene

- **Conventional Commits**: Format all commit messages as `<type>(<scope>): <imperative summary>` where `<type>` is one of `feat`, `fix`, `docs`, `chore`, `refactor`, `test`, `ci`, `perf`, `build`.
  - Examples: `feat(audio): add adaptive PI clock-drift resampler`, `fix(wasapi): isolate AUDCLNT_E_DEVICE_INVALIDATED teardown`.
- **Branch Discipline**:
  - Never force-push (`git push --force`) or rewrite history on `main`.
  - Never commit build artifacts (`target/`, `dist/`, `*.exe`, `*.msi`, `*.pdb`), local secrets (`.env*`, signing certificates `*.pfx`/`*.p12`), or OS clutter (`Thumbs.db`).
  - **Local-Only Guard**: Do not run `git push` or publish GitHub releases unless explicitly authorized by the user.

## 2. GPL-3.0 Dependency & Legal Gate

- Preserve `LICENSE` (GNU General Public License v3.0) unmodified.
- Before adding any crate to `Cargo.toml` (Phase 1+), verify its license is GPL-3.0-compatible (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`, `MPL-2.0`).
- Reject crates with `GPL-2.0-only`, proprietary/non-commercial clauses, or unverified license metadata. Run `cargo deny check licenses` once configured.

## 3. Mandatory Pre-Merge Verification Gates

### Phase-0 Gate (Active until `Cargo.toml` exists)
1. Required directory tree exists (`docs/prd`, `docs/architecture`, `docs/adr`, `docs/qa`, `docs/release`, `src`, `tests`, `scripts`, `.github/workflows`) and required root files exist and are non-empty.
2. `LICENSE` matches `origin/main` GPL-3.0 verbatim.
3. PowerShell scripts (`scripts/*.ps1`) parse cleanly with zero AST syntax errors and execute safely with Phase-0 exit-0 guards:
   - `scripts/check-env.ps1`
   - `scripts/test.ps1`
   - `scripts/build.ps1`
   - `scripts/package.ps1`
4. `.agents/skills/*/SKILL.md` files pass YAML frontmatter checks (`name` matches directory, `description` `<= 1024` chars, `license: GPL-3.0`, `version: "1.0.0"` quoted).

### Rust Application Gate (Mandatory once `Cargo.toml` exists)
All of the following must pass with zero errors and zero warnings before merging to `main`:
1. `cargo fmt --check`
2. `cargo clippy --all-targets -- -D warnings`
3. `cargo test` (including `tests/unit`, `tests/integration`, and speaker-less `tests/audio_sim`)
4. `cargo build --release --target x86_64-pc-windows-msvc`
5. Binary size & subsystem check (confirm `windows` GUI subsystem, zero console flash, and release `.exe` under `< 5 MB` target budget).
