---
category: Changed
changelog: adk-agui's AdkAgent::new takes a rusty_tokio runtime Handle instead of a tokio one; agui-agent-server runs on rusty_tokio.
---
## 2026-12-22 - adk-agui and agui-agent-server off tokio

- **Changed:** `AdkAgent::new(runner, handle)` now takes `rusty_tokio::runtime::Handle` (was `tokio::runtime::Handle`). `adk-agui` and `agui-agent-server` drop their `tokio` dependency; tests use `rusty_tokio::runtime::Runtime`. Owner-approved API change (Nano, 2026-12-22). Part of #908 (card #412).
- **Known limitations:** callers must pass a `rusty_tokio` handle. `adk-a2a` tests and `weather-agent` move in their own PRs.
