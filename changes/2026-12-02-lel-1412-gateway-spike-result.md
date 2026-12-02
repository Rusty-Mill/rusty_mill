---
category: Added
changelog: Recorded the #1412 gateway OAuth spike result (pass, with gateway gaps) and the order for S4.
---
## 2026-12-02 - Let Em Loose #1412: gateway login spike result

- **Added:** the result of the one approved live-token spike. Through `rusty_agent_gateway`, the Claude CLI answered while holding no login itself; the gateway added the subscription bearer and `anthropic-beta: oauth-2025-04-20`. The spike doc's status and a pending decision record it.
- **Known limitations:** the gateway reads its key once with no reload while the token lasts about 4 hours, and it replaces the CLI's `anthropic-beta` header instead of merging it. Builders don't switch to the gateway until a gateway slice fixes these.
