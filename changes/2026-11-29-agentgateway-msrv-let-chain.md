---
category: Fixed
changelog: agentgateway compiles at its declared rust-version 1.88 again; the revoked-token check uses a let chain instead of an `if let` match guard.
---
## 2026-11-29 - agentgateway builds at Rust 1.88 again

- **Fixed:** The revoked-token check added in #1382 slice 3 used an `if let` match guard, which Rust 1.88 does not support. That broke the "compile at declared rust-version" CI job on `main`. The check is now a let chain inside the `Ok(claims)` arm. It behaves the same: a revoked token is refused before its claims are attached to the request.
