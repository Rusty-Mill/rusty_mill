---
category: Changed
changelog: adk-a2a's tests and the a2a-agent-server example run on rusty_tokio; no tokio dependency left in either.
---
## 2026-12-22 - adk-a2a tests and a2a-agent-server off tokio

- **Changed:** `adk-a2a`'s integration tests use `#[rusty_tokio::test]`, `rusty_tokio::spawn` and `rusty_tokio::time::sleep`, and `a2a-agent-server` uses `#[rusty_tokio::main]`. The `tokio` dev-dependency and the example's `tokio` dependency are gone (card #1325).
- **Known limitations:** `adk-agui`, `agui-agent-server`, `rusty-adk` (via `adk-agui`) and `weather-agent` still use tokio; they move with card #412 (public API change) and the reqwest-based live models.
