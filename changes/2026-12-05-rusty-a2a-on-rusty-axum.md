---
category: Changed
changelog: rusty_a2a's server runs on rusty_axum instead of axum; `into_router` and `AgentServices::router` take the application's tokio runtime handle, and `serve_on`/`serve_http_on` serve on a pre-bound listener.
---
## 2026-12-05 - rusty_a2a server on rusty_axum

- **Changed:** `rusty_a2a`'s JSON-RPC and REST server is built on `rusty_axum` (Mill Board #135, parent #35; Nano approved the API change). The HTTP transport runs on a `rusty_tokio` runtime of its own and enters the application's `tokio` runtime around each request through `rusty_axum_tokio`'s `TokioBridge`, since the engine, executors and push delivery still run on `tokio`. The gRPC server shares the same runtime-per-server lifecycle code (`server::serving`).
- **Changed (API):** `AgentServer::into_router` and `AgentServices::router` return a `rusty_axum::Router` and take a `tokio::runtime::Handle`. New `AgentServer::serve_on` and `AgentServices::serve_http_on` serve on a listener the caller has already bound. `serve` and `serve_http` keep their signatures and now stop when their future is dropped. The returned router carries the bridge as a layer, so an application merges its own routes into it (`router(app).merge(mine)`); `rusty_axum` refuses the reverse.
- **Changed:** `adk-a2a`'s tests and the `a2a-agent-server` example use `serve_on` and no longer depend on `axum`.
- **Added:** `tests/wire_contract.rs` pins the server's wire format in raw bytes (Agent Card caching and `304`, JSON-RPC error statuses and ids, SSE framing). It passed against axum before the move and passes unchanged after it.
- **Removed:** the root `axum` workspace entry. With #2121 merged, nothing CI builds uses it; frozen Nexus's `nexus-memory-hub` still names it on `main` until #2125 lands, and frozen crates are not built.
