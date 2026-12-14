---
category: Changed
changelog: Async runtime inventory no longer lists the removed rusty-ibm-acp among the crates still on eventsource-stream.
---
## 2026-12-14 - Inventory: rusty-ibm-acp is gone

- **Changed:** `docs/research/ASYNC-RUNTIME-INVENTORY.md` said `rusty-ibm-acp` still used `eventsource-stream` until M3. The crate was removed on 2026-12-05, so Mill Board #1286 (its `client` feature migration) has no work left.
