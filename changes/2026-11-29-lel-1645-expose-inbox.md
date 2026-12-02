---
category: Added
changelog: Let Em Loose #1645 script that publishes the BaileyAi inbox board to claude.ai through Tailscale Funnel.
---
## 2026-11-29 - Let Em Loose #1645: publish the inbox board through Tailscale Funnel

- **Added:** `1645-expose-inbox.sh`, its prompt and tested helpers: sets the board's OAuth issuer to BaileyAi's ts.net name, publishes only `/mcp`, `/health` and the OAuth routes through Funnel, and verifies the UI and `/api` stay private.
- **Changed:** `1092-deploy-board.sh` takes `LEL_GUARD_VERIFY=0` to install the bbp guard without `verify`, whose host change is not authorised yet.
- **Changed (review):** the pre-flight checks the whole Funnel config, the loopback listener and the issuer; a failure after the first mount removes that run's mounts; the connector signs in with its own `lel-inbox` credential, not the bootstrap admin token; offline fixtures cover mid-sequence failure and unexpected settings.
- **Changed (review 2):** rollback reconciles the live Funnel status against the pre-flight snapshot instead of trusting mount exit codes, and reports nothing public only when the status reads empty; the credential lookup tells absent from failed or half-present and never mints on those; the lookup runs in the pre-flight, before any write, and the script's final stop line no longer claims a clean rollback.
- **Known limitations:** not run on BaileyAi yet; Funnel's real status JSON and Host forwarding are checked by the script at run time.
