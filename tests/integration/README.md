# `tests/integration/` — Integration Tests (Placeholder)

> **Phase 0 Placeholder** — No `.rs` test files exist yet.

## Planned Coverage
- Lock-free control command queue (`AddSink` / `RetireSink` / `ReclaimRetiredSink`) under concurrent producer/consumer threads.
- Self-routing loopback feedback guard enforcement when legacy endpoint loopback is active.
- Mock `IMMNotificationClient` state transitions (device removal, default device change, A2DP ↔ HFP switch).
