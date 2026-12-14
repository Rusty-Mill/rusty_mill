---
category: Changed
changelog: rp-server builds its chat SSE with rusty_stream::stream! and drops futures-util.
---
## 2026-12-14 - rp-server drops futures-util

- **Changed:** `rp-server` streams chat SSE with `rusty_stream::stream!` and no `Compat` edge, and its tests read reqwest's byte stream through `rusty_stream::Compat` (#1257). The dependency ratchet allowlist loses the `futures-util` entry.
- **Known limitations:** `futures-util` still reaches `rp-server`'s tree through tokio-postgres until #1305.
