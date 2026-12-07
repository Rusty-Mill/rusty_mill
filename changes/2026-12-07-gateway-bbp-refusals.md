---
category: Added
changelog: The gateway's `bbp` e2e test now covers bad and expired tokens, a role refusal and a paused task, and the gateway README documents the `bbp` target (Let Em Loose #1417).
---
## 2026-12-07 - bbp behind the gateway: remaining refusal cases and docs

- **Added:** four `lel_e2e` gateway tests: a token with a bad signature and an expired token reach nothing; a post the lens's BBP role lacks is refused `Forbidden` by BBP; a paused task refuses the session `WrongState`. With #2099 and #2112 this completes the case list in the #1417 design §5.
- **Added:** a "A lens on the board: the `bbp` target" section in the `rusty_agent_gateway` README with the target and critic policy examples.
- **Changed:** design §5 names the test's real home (`crates/tools/lel_e2e/tests/bbp_gateway.rs`).
- **Known limitations:** not deployed; the BaileyAi gateway config and its read access to the BBP master are still separate approvals.
