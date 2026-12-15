---
category: Changed
changelog: rusty_axum streamed bodies and Sse now take rusty_stream::Stream, and rusty_axum and rusty_axum_tokio no longer depend on futures-core.
---
## 2026-12-14 - rusty_axum on rusty_stream::Stream

- **Changed:** `Body::from_stream`, `BodyStream`, `Sse::new` and the re-exported `rusty_axum::Stream` now use `rusty_stream::Stream` instead of `futures_core::Stream` (card #1253). rusty_a2a, rp-server and rk-app wrap their `futures_core` streams in `rusty_stream::Compat` at the call site until their own migrations (#1285, #1323, #1312, #1328).
- **Known limitations:** public API break for outside callers that pass `futures_core` streams; wrap them in `rusty_stream::Compat` (feature `futures-core`).
