---
category: Changed
changelog: "rk-app runs on rusty_tokio only: the gateway drops the TokioBridge layer and rusty_axum_tokio, and the binary no longer installs the fallback runtime (card #1328)."
---
## 2026-12-22 - rk-app on rusty_tokio

- **Changed:** `rk-app`'s runtime (`#[rusty_tokio::main]`), `acp`, `mcp_server` (signals, `select!`, handoff channel), `Session`'s MCP lock, the gateway and all its tests use `rusty_tokio`. The gateway serves on the caller's runtime instead of a private one, and `rk-app` no longer depends on `tokio` or `rusty_axum_tokio`.
- **Changed (public API):** `Gateway::router` takes no runtime `Handle`; `acp::run`'s reader needs `Send + 'static` and its writer `Send`; `mcp_server::build_server` takes a `rusty_tokio` `Handle`. Awaiting Nano's approval.
- **Known limitations:** `futures` stays for the gateway's SSE channel (M2). The desktop shell still installs the fallback runtime.
