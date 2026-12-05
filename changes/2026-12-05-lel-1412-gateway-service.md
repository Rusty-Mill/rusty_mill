---
category: Added
changelog: A loopback-only `systemd --user` service and config that run rusty_agent_gateway on 127.0.0.1:18412, forwarding `POST /v1/messages` to Anthropic with the host Claude CLI's login (#1412).
---
## 2026-12-05 - Let Em Loose #1412: gateway service on the host

- **Added:** `crates/apps/rusty_agent_gateway/deploy/rusty-agent-gateway.service` and `claude-gateway.yaml`. The service runs `agentgateway --host 127.0.0.1` on port 18412 with one route: `POST /v1/messages` to `https://api.anthropic.com`, `backendAuth.keyFile` on the CLI's credentials file (re-read when it changes), `anthropic-version` and `anthropic-beta: oauth-2025-04-20` merged with the caller's betas. README sections for install, check and removal. Nano's yes (decision card, 2026-12-05) is recorded; it clears the second S4 gate of D356 (the first, a refresh logged before expiry, was met on 2026-12-05).
- **Verified:** a new `agentgateway` test builds the shipped template as installed (`@HOME@` replaced, only the upstream and port swapped for a mock) and checks the upstream sees the path `/v1/messages`, the file's login as the bearer, `anthropic-version`, and the merged `anthropic-beta`.
- **Known limitations:** not installed yet; it goes on BaileyAi by hand after merge. The route checks no caller credential, so any local process on the host can use the login through loopback. Builders still use D166's read-only `~/.claude` root until the S4 code PR switches them over.
