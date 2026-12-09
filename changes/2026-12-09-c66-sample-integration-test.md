---
category: Changed
changelog: Add a test that runs the C66 sample plugin through a real server.
---
## 2026-12-09 - C66 sample plugin tested through the server

- **Changed:** `server/tests/plugin.rs` runs the SDK's `rusty-mux-block-counter` under a server: launch by type, `counter.add` and `counter.get` calls from the lease holder, the draw and the `changed` event.
- **Known limitations:** Unix only, like the rest of that file.
