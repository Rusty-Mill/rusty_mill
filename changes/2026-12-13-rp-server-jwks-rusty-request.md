---
category: Changed
changelog: rp-server fetches its JWKS with rusty_request and no longer depends on reqwest.
---
## 2026-12-13 - rp-server JWKS fetch on rusty_request

- **Changed:** `rp-server`'s JWT verifier fetches the JWKS document with `rusty_request` (10 s total timeout, no connection pool, 1 MiB body cap) instead of reqwest. Caching, negative caching and key-rotation refetch are unchanged. `cargo tree -p rp-server -e normal` shows no reqwest.
- **Known limitations:** there is no separate 5 s connect timeout; the 10 s total timeout bounds it. reqwest stays as a dev-dependency (the HTTP endpoint tests' client).
