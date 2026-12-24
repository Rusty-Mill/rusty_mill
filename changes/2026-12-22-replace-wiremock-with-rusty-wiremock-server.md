---
category: Changed
changelog: wiremock is gone from the workspace; rp-providers, rp-router, rp-server and the rusty_search backends test against rusty_wiremock's new matcher-driven mock server.
---
## 2026-12-22 - Replace wiremock with an in-house mock HTTP server (#1372)

- **Added:** `rusty_wiremock` feature `server` (`rusty_wiremock::mock`): `MockServer`, `Mock::given(..).and(..).respond_with(..).expect(n).up_to_n_times(n).mount(..)`, `ResponseTemplate` (JSON, raw and string bodies, headers, delay) and the `method`, `path`, `header`, `query_param`, `body_json`, `body_partial_json`, `body_string_contains` and `basic_auth` matchers, plus custom `Match`. Request capture, `verify` and `reset` included. It uses one OS thread per connection, reads the whole request before replying (Windows 10054), has no runtime of its own and adds no third-party dependency.
- **Changed:** rp-providers, rp-router, rp-server (jwt tests) and the six rusty_search backends moved off `wiremock` by changing imports. Their mock-driven tests now run on `#[rusty_tokio::test]` without `install_fallback()`; rp-providers no longer needs `tokio` at all. The `wiremock` workspace dependency, its `deny.toml` hyper wrapper and the ratchet allowlist entries are removed.
- **Known limitations:** rp-server's `http_endpoints.rs` stays on `#[tokio::test]` for its rmcp client and `TokioBridge` (#1370, #1326), and rp-router's persistence tests stay on tokio for tokio-postgres (#1305); both now use the new mock.
