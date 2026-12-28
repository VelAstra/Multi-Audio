# `tests/unit/` — Unit Tests (Placeholder)

> **Phase 0 Placeholder** — No `.rs` test files exist yet.

## Planned Coverage
- SPSC ring buffer wrap-around, capacity invariants, and zero-allocation push/pop verification.
- Channel matrix upmix/downmix (`0.5 * (L + R)` HFP mono, ITU 5.1/7.1 downmix) and gain smoothing.
- Delay line (`0–500 ms`) accuracy, subnormal float flushing, and `NaN`/`Inf` clamping.
- Settings/preset serialization and offline-device retention.
