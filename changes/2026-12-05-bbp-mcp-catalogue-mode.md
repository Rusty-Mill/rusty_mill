---
category: Added
changelog: `bbp mcp` with `BBP_CATALOGUE=claims` serves only the claims tool list, for a gateway's base process (Let Em Loose #1417, O3).
---
## 2026-12-05 - bbp mcp: catalogue-only mode for the gateway

- **Added:** `BBP_CATALOGUE=claims` makes `bbp mcp` answer `initialize`, `ping` and `tools/list` with the claims catalogue and refuse every `tools/call`. It opens no store, holds no credential, and refuses to start alongside any binding variable. A gateway runs it as the `bbp` target's base process, so gateway start depends on no task existing (Nano's O3 choice, 2026-12-05). The `lel_e2e` gateway test now uses it.
- **Known limitations:** not deployed; the BaileyAi gateway config and its access to the BBP store are still separate approvals.
