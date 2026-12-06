---
category: Removed
changelog: rusty_mcp_client_native no longer depends on axum; its rmcp interop test serves rmcp from rusty_axum.
---
## 2026-12-05 - rusty_mcp_client_native off axum

- **Removed:** `axum` from `rusty_mcp_client_native`'s dev-dependencies (Mill Board #137, parent #35). `tests/rmcp_server.rs` still runs the client against `rmcp`'s independent Streamable HTTP server, with and without sessions. It now hosts that server on `rusty_axum`, which calls `StreamableHttpService::handle` and streams its SSE response back, behind `rusty_axum_tokio`'s `TokioBridge` for rmcp's tokio code. Neither axum nor hyper is in this crate's dependency tree anymore.
- **Known limitations:** the test now names `http` and `http-body`, which are rmcp's own request and response types and already in its tree. #1389 should list them with the rmcp oracle exceptions.
