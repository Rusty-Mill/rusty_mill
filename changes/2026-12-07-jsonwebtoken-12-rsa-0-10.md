---
category: Security
changelog: Moved to upstream jsonwebtoken 12 and rsa 0.10, dropping the vendored jsonwebtoken patch and the RUSTSEC-2023-0071 (Marvin) ignore.
---
## 2026-12-07 - jsonwebtoken 12 and rsa 0.10

- **Security:** the workspace and its four direct users (`rp-server`,
  `orch-token`, `agentgateway-auth`, and the `agentgateway` and
  `rusty_mcp_middleware` tests) move from jsonwebtoken 11 to 12. jsonwebtoken
  12 depends on `rsa` 0.10, which fixes RUSTSEC-2023-0071 / GHSA-c38w-74pg-36hr
  (Marvin timing attack, Dependabot #335), and on the fixed RustCrypto stack
  (`crypto-bigint` 0.7.12, `p256`/`p384` 0.14, `ed25519-dalek` 3). That retires
  the vendored jsonwebtoken 11.0.0 patch for RUSTSEC-2026-0387, its `deny.toml`
  RUSTSEC-2023-0071 ignore, and jsonwebtoken's share of the
  `curve25519-dalek` 4.1.3 graph (RUSTSEC-2026-0620 now names three parents).
  The lock loses `rsa` 0.9, `num-bigint-dig`, `ed25519-dalek` 2 and
  `crypto-bigint` 0.7.6.
- **Changed:** jsonwebtoken 12 refuses empty HMAC keys. `rp-server`'s
  `JwtVerifier::new` now treats an empty HS256 secret as absent: it uses
  `jwks_url` when set, otherwise JWT auth stays off with the startup warning,
  instead of accepting tokens signed with an empty key. A test covers both.
- **Changed (tests only):** RSA test keys come from `rsa` 0.10's own OS RNG
  (`SysRng`, through its re-exports) instead of `rand` 0.8, which `rsa` 0.10 no
  longer accepts. The unused `rand` dev-dependency goes from
  `rusty_mcp_middleware`, `agentgateway-auth` and `agentgateway`.
- **Known limitations:** cargo-deny was not run locally; CI's cargo-deny job
  checks the advisories.
