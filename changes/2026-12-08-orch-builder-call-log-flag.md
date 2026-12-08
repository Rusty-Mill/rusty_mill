---
category: Added
changelog: rusty_orch builder run takes an optional --call-log and posts the gateway call-log witness on the claim after the session (#1382 slice 5).
---
## 2026-12-08 - orch builder: optional --call-log witness

- **Added:** `rusty_orch builder run|rerun` accepts `--call-log <absolute dir>` (the gateway's `lelPolicy.callLog`). When set, orch reads its token's log after the session ends and posts the head per MCP session and each denial on the claim as host findings (D401, D402). Best effort: a failure is a stderr line and never changes how the session ends.
- **Known limitations:** The gateway writes a session's head when the session ends, and orch revokes the token afterwards, so a head can read "unsealed". The ACP mismatch evidence (Q92) and the overlay and exec-log digests (PR D, after #1380) are later PRs.
