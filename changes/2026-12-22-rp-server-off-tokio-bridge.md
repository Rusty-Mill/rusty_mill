---
category: Changed
changelog: "rp-server: runs on #[rusty_tokio::main] with no tokio runtime; the rusty_axum_tokio TokioBridge layer and install_fallback() are gone (card #1326)."
---
## 2026-12-22 - rp-server: drop the TokioBridge layer

- **Changed:** `rp-server`'s `main` is `#[rusty_tokio::main]`; the server binds and serves on that runtime directly. The `TokioBridge` layer, the `rusty_axum_tokio` dependency, `install_fallback()` and the second runtime thread are removed. The global concurrency cap is a `rusty_tokio::sync::Semaphore`, and stdio MCP serves through `rusty_tokio::task::spawn_blocking`. Unit tests moved to `#[rusty_tokio::test]`.
- **Changed (API):** `rp_server::build_app(state)` and `rp_server::serve(state, listener)` no longer take a tokio `Handle`, and `AppState::concurrency_limiter` holds a `rusty_tokio` semaphore. Only `main` and the crate's own tests call them.
- **Why:** card #1326; #1305 (PR #2553) contained rp-router's tokio-postgres runtime, and #1284 moved the JWKS fetch off reqwest.
- **Known limitations:** tokio stays a dev-dependency for the wiremock-based tests and the reqwest test client until #1372. rp-router still owns a private tokio runtime for Postgres.
