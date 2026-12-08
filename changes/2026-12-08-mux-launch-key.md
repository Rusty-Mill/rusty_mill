---
category: Added
changelog: A mux launch can carry an idempotency key, so a launcher that cannot tell whether its launch happened asks again without starting a second program.
---
## 2026-12-08 - Mux launch idempotency key (card #1635)

- **Added:** `Launch.key` (field 86, `Features::LAUNCH_KEY` = second word bit 10, D691). The server refuses a launch whose key is already on a block, naming that block, and lists a block's key in a new `Entry::LaunchKey` (kind 7) to a client that negotiated the bit. `rusty-mux-ctl own` accepts `"key"` on a launch. Approved by Nano's card tap of 2026-12-08 (`lel:1635:reconciler-command-and-mux-key`); it is what the orchestrator's reconciler will use to find a block it launched but did not record.
- **Public API and wire:** additive; an older server skips the field (`own` refuses a keyed launch to one that did not offer the bit), an older client never sees the entry.
- **Known limitations:** the key is kept in memory and not across a server restart. Nothing sets a key yet: the orchestrator's launcher and reconciler follow in their own PRs.
