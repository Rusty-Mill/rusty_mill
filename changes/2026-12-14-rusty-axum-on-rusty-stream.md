---
category: Changed
changelog: rusty_axum streamed bodies and Sse take rusty_stream::Stream, so rusty_axum, rusty_axum_tokio and rp-server drop futures-core and futures-util.
---
## 2026-12-14 - rusty_axum on rusty_stream::Stream

- **Changed:** `rusty_axum::Stream`, `Body::from_stream`, `BodyStream` and `Sse` are bound on `rusty_stream::Stream` instead of `futures_core::Stream` (#1253). `rusty_axum` and `rusty_axum_tokio` no longer depend on `futures-core`. Callers holding a `futures_core` stream wrap it in `rusty_stream::Compat` (feature `futures-core`).
- **Changed:** `rp-server` builds its chat SSE with `rusty_stream::stream!` and drops `futures-util` (#1257). The dependency ratchet allowlist loses those entries.
- **Known limitations:** public API change in `rusty_axum`; owner approval of the new signatures is recorded on the PR.
