---
category: Added
changelog: lel_e2e: end-to-end tests that orch-minted builder tokens work, and only work, through the real gateway (Let Em Loose #1382 slice 4a, D298).
---
## 2026-11-30 - orch's builder token checked end to end by the real gateway

- **Added:** `crates/tools/lel_e2e`, a test-only crate (tools layer) that depends on both orch and the gateway so neither imports the other (D102). It mints through orch's own builder token path and drives a real gateway built from YAML (`jwtAuth` over orch's JWKS entry, `lelPolicy` with orch's revoked list). An orch token reaches its lens tools and no others; no token, a foreign key, an expired token, a stale policy digest, another audience, and a token revoked when its session ends are refused, while other sessions keep working.
- **Known limitations:** Linux only, like orch's token module. The jailed toy agent and the gateway-only egress check are slice 4b, after #1412's egress lands.
