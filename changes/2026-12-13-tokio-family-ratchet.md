---
category: Changed
changelog: The dependency policy job now fails on any new tokio-family dependency outside a shrinking per-crate allowlist.
---
## 2026-12-13 - CI ratchet for tokio-family dependencies

- **Changed:** `check_workspace_deps.py` pins `tokio`, `futures*`, `async-stream`, `tokio-util`, `tokio-stream`, `tokio-test`, `reqwest`, `axum`, `eventsource-stream` and `wiremock` per workspace crate, in both directions, seeded from a fresh `cargo metadata` scan (40 crates). Each entry names its reason and the card that removes it (#686).
- **Known limitations:** the owning card per entry is a best-effort mapping from the Mill Board; reviewers should correct any that are wrong.
