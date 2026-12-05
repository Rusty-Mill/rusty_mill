---
category: Changed
changelog: nexus-memory-hub (frozen Nexus) serves on rusty_axum and rusty_tokio instead of axum and tokio.
---
## 2026-12-05 - nexus-memory-hub on rusty_axum

- **Changed:** `nexus-memory-hub` now runs on `rusty_axum` and `rusty_tokio` instead of axum and tokio. Nano chose on 2026-12-05 to migrate it rather than delete it (Mill Board #138, parent #35). The routes, auth and JSON wire format are unchanged. `nexus_memory_hub::serve` now takes a `std::net::TcpListener` and a shutdown future, and blocks on a two-worker runtime of its own until that future completes. Its stop is bounded: up to 5 s for requests in flight, then up to 5 s for the runtime. The binary passes a future that never completes. The tests own their hub through a test-only helper, `nexus-memory-hub/tests/support/hub.rs`, which the `nexus-memory` sync tests share through `#[path]`. Dropping that helper stops the hub and joins its thread.
- **Known limitations:** Nexus is frozen (`crates/apps/nexus/FROZEN.md`), so CI does not build either crate. The hub's tests were run locally with it temporarily added to the workspace, and they pass. That needed `r2d2_sqlite` 0.36 in place of the root 0.33 entry. Frozen Nexus already fails to resolve on `main` because the root `rusqlite` moved to 0.41. That drift predates this change and is not fixed here. The `nexus-memory` test edits weren't compiled, because that crate needs most of the rest of Nexus (`nexus-kernel`, `nexus-plugins`, `nexus-storage`, and through them `nexus-database`).
