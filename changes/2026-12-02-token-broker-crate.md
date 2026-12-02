---
category: Added
changelog: Added rusty_token_broker, a GitHub App installation-token broker for cloud agent sessions (Millwright token-broker v1).
---
## 2026-12-02 - rusty_token_broker: GitHub App token broker v1

- **Added:** `crates/apps/rusty_token_broker`, a small blocking service on `rusty_serve` that returns a 1 h, one-repo GitHub App installation token to a session presenting a valid bearer (`POST /v1/token`, `GET /healthz`). Implements the work order's check order (kill switch, bearer, body, repo allowlist, hourly cap, live cap, GitHub mint), RS256 App JWTs on `ring` (PKCS#8 or PKCS#1 PEM), per-bearer limits of 30 mints per sliding hour and 10 live tokens, validity windows for bearer rotation, a JSON-lines audit log that fails closed, and SIGTERM draining. Tests use an injected clock and a fake GitHub server.
- **Known limitations:** the listener is plain HTTP (a non-loopback `listen` is refused unless `behind_tls_terminator = true`) because `rusty_serve` cannot wrap an accepted stream in `rusty_tls`; TLS is a documented seam in `server.rs` and needs a terminator in front until `rusty_serve` changes. Limits reset on restart. Not deployed or switched on: that waits for the g1 ruleset change and test E.
