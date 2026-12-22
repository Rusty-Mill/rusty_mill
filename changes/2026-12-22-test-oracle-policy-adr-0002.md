---
category: Changed
changelog: ADR-0002 records the test-oracle policy: no tokio-family crate in dev-dependencies except rusty_tokio's own parity tests.
---
## 2026-12-22 - Test-oracle policy recorded in ADR-0002

- **Changed:** ADR-0002 gains a status entry (owner decision of 2026-12-14, card #1239): test code may not keep tokio, axum, rmcp, h2, tonic, hyper, wiremock or similar; oracles and mocks are replaced with first-party equivalents. The one exception is `rusty_tokio`'s own tokio parity tests, a named, CI-pinned, dev-only oracle.
- **Known limitations:** docs only. The replacements are tracked in #1369 to #1372.
