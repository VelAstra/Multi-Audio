## Summary
Describe the change, motivation, and any related issue or ADR.

## Verification Checklist
- [ ] `.\scripts\check-env.ps1` passes
- [ ] `cargo fmt --check` passes
- [ ] `cargo clippy --all-targets -- -D warnings` passes with 0 warnings
- [ ] `cargo test` passes (`unit`, `integration`, `audio_sim`)
- [ ] Real-time audio callbacks remain allocation-free, lock-free, and panic-free
- [ ] UI changes preserve `HighContrast` (`GetSysColor`) and Per-Monitor V2 DPI scaling
