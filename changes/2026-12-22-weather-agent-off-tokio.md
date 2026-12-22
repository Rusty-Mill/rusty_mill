---
category: Changed
changelog: The weather-agent example runs on rusty_tokio and no longer depends on tokio.
---
## 2026-12-22 - weather-agent example off tokio

- **Changed:** `weather-agent` uses `#[rusty_tokio::main]` instead of `#[tokio::main]` plus the fallback runtime, and drops its `tokio` dependency. Its live models already use `rusty_request` since #1282. Part of #908 (card #412).
- **Known limitations:** `adk-agui` and `agui-agent-server` still take a tokio `Handle`; that needs an API decision.
