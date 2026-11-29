---
category: Added
changelog: Let Em Loose #1645 script that publishes the BaileyAi inbox board to claude.ai through Tailscale Funnel.
---
## 2026-11-29 - Let Em Loose #1645: publish the inbox board through Tailscale Funnel

- **Added:** `1645-expose-inbox.sh`, its prompt and tested helpers: sets the board's OAuth issuer to BaileyAi's ts.net name, publishes only `/mcp`, `/health` and the OAuth routes through Funnel, and verifies the UI and `/api` stay private.
- **Changed:** `1092-deploy-board.sh` takes `LEL_GUARD_VERIFY=0` to install the bbp guard without `verify`, whose host change is not authorised yet.
- **Known limitations:** not run on BaileyAi yet; Funnel's status JSON shape and Host forwarding are checked by the script at run time, not in CI.
