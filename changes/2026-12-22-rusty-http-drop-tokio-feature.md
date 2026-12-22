---
category: Removed
changelog: rusty_http drops its `tokio` feature and `tokio_native` adapter; rusty_request's foreign-executor test runs on a hand-rolled executor instead of tokio.
---
## 2026-12-22 - Remove rusty_http's `tokio` feature (card #1371)

- **Removed:** the `rusty_http` `tokio` feature, the `tokio_native` module (`AsyncTransport`, `Replay`) and the optional and dev `tokio` dependencies. Nothing in the workspace enabled the feature since `rusty_tail` moved to `async_tokio`. Public API removal, approved by Nano (D1161 pointer: his tap on option "Approve, start #1371" of decision card `cmsg_01L66uenuMCZYcNXkJpbB63zTyw6xn17Q7KWk3kjFQB3C3`, user `user_017VLiNhKozoDrKfnzzxWqhg`, 2026-12-22T19:13:01Z; no D-number yet, see the `UNLOGGED:` decision comment on card #1371).
- **Changed:** `rusty_request`'s `tests/foreign_executor.rs` polls its requests from a minimal park/unpark `block_on` instead of `#[tokio::test]`, per the oracle policy (card #1239, PR #2567); the `tokio` dev-dependency is gone. The two allowlist entries and inventory rows for #1371 are removed.
- **Known limitations:** none known.
