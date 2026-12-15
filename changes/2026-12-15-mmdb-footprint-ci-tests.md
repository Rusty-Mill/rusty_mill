---
category: Changed
changelog: CI now runs the footprint example's unit tests.
---
## 2026-12-15 - Footprint example tests run in CI

- **Changed:** `tests/footprint.rs` includes `examples/footprint.rs` so `cargo nextest run` runs its 4 unit tests, which example targets skipped. Test-only.
- **Known limitations:** none.
