# ADR-0002: License Selection — GNU GPL-3.0

- **Status**: Accepted
- **Date**: 2026-12-28
- **Deciders**: VelAstra / Multi-Audio Architecture Bootstrap

---

## Context

The repository requires an explicit licensing decision between **Proprietary / All Rights Reserved** and **GPL-3.0** as the strictest open-source copyleft license choice. Additionally, `origin/main` (`d2c9abffcc593c7c651e006c0efad67f88cc428d`) already ships with `LICENSE` containing **GNU General Public License v3.0 (GPL-3.0)**.

---

## Decision

Retain and enforce **GNU General Public License v3.0 (`GPL-3.0`)** as the project license.

---

## Rationale

1. **Consistency with Upstream Origin**: `VelAstra/Multi-Audio` already initialized `origin/main` with `LICENSE` (`GNU General Public License v3.0`, 35,149 bytes).
2. **Strictest Open-Source Copyleft Protection**: For a public GitHub repository, GPL-3.0 provides the strongest source-disclosure guarantee: any distributed binary, modified fork, or linked derivative work must also be distributed under GPL-3.0 with full corresponding source code and explicit patent grant protections.
3. **Rust Ecosystem Compatibility**: Virtually all foundational Rust Windows/audio crates (`windows`, `rtrb`, `ringbuf`, `rubato`, `serde`) use permissive `MIT` / `Apache-2.0` licenses that combine cleanly with GPL-3.0.

---

## Consequences & Dependency Policy

- `LICENSE` in the repository root is preserved verbatim.
- Every crate added to `Cargo.toml` in Phase 1+ **must** carry a GPL-3.0-compatible license (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`, `MPL-2.0`, or `GPL-3.0`).
- GPL-3.0-incompatible licenses (proprietary closed SDKs, `GPL-2.0-only`, `SSPL`, `Commons Clause`) are prohibited.
- Future CI should integrate `cargo-deny` (or license-check scripts) to enforce compliance automatically before releases.
