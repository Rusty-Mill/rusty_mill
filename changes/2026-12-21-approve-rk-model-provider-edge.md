---
category: Changed
changelog: Approve the rk-model dependency on rp-core and rp-providers in the workspace layer policy.
---
## 2026-12-21 - Approve rk-model on the provider crates

- **Changed:** `APPROVED_APP_EDGES` gains `rk-model -> rp-core` and `rk-model -> rp-providers`, the owner-approved cross-family edges for the ChatModel adapter.
- **Known limitations:** exact edges only; nothing else in `rusty_key` may depend on `rusty_provider`.
