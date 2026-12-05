---
category: Changed
changelog: nexus-memory-hub (frozen Nexus) serves on rusty_axum and rusty_tokio instead of axum and tokio.
---
## 2026-12-05 - nexus-memory-hub on rusty_axum

- **Changed:** `nexus-memory-hub` now runs on `rusty_axum` and `rusty_tokio` instead of axum and tokio. Nano chose on 2026-12-05 to migrate it rather than delete it (Mill Board #138, parent #35). The routes, auth and JSON wire format are unchanged. `nexus_memory_hub::serve` now takes a `std::net::TcpListener` and blocks on a runtime of its own. Callers run it on a thread, as the hub's own binary and the `nexus-memory` sync tests now do.
- **Known limitations:** Nexus is frozen (`crates/apps/nexus/FROZEN.md`), so CI does not build either crate. The hub's tests were run locally with it temporarily added to the workspace, and they pass. That needed `r2d2_sqlite` 0.36 in place of the root 0.33 entry. Frozen Nexus already fails to resolve on `main` because the root `rusqlite` moved to 0.41. That drift predates this change and is not fixed here. The `nexus-memory` test edits weren't compiled, because that crate needs the rest of Nexus.
