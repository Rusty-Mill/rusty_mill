---
category: Changed
changelog: rusty_a2a's `server` feature runs on rusty_tokio, rusty_stream and rusty_request, with no tokio, reqwest, tokio-stream, tokio-util or async-stream.
---
## 2026-12-20 - rusty_a2a: server off tokio

- **Changed (public API, approved by Nano):** `AgentServices::router`, `AgentServer::into_router` and `AgentServices::grpc_router` no longer take a `tokio::runtime::Handle`. `RequestContext::cancellation` is `rusty_tokio::sync::CancellationToken`. Streams the engine returns are `rusty_stream::Stream`. Executors run on `rusty_tokio`, so they must use `rusty_tokio` timers and I/O, not `tokio`'s.
- **Changed:** `serve*` still start a runtime of their own and can be awaited from any executor. Push webhook delivery uses `rusty_request` (DNS pinning via `ClientBuilder::resolve_to_addrs`, redirects off) instead of `reqwest`.
- **Removed:** the gRPC server's tokio bridge (`on_app`, `feed`) and the `rusty_axum_tokio` dependency. `cargo tree -p rusty_a2a --no-default-features --features server -e normal` shows none of tokio, tokio-stream, tokio-util, async-stream, reqwest or futures-core.
- **Fixed:** a pinned address keeps its IPv6 scope id when the URL port is applied (`rusty_request`).
- **Known limitations:** the `grpc` feature's client bridge and the tests still use `tokio`; `reqwest` and `tonic` stay as dev oracles (M6, #1369-#1372).
