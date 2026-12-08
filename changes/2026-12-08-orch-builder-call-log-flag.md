---
category: Added
changelog: rusty_orch builder run takes an optional --call-log and posts the gateway call-log witness on the claim after the session (#1382 slice 5).
---
## 2026-12-08 - orch builder: optional --call-log witness

- **Added:** `rusty_orch builder run|rerun` accepts `--call-log <absolute dir>` (the gateway's `lelPolicy.callLog`). When set, once the session is over and saved orch revokes its token, and only if teardown is confirmed (cgroup empty, holder gone) reads its token's log and posts the head per MCP session and each denial on the claim as host findings (D401, D402). Best effort: a failure is a stderr line and never changes how the session ends.
- **Known limitations:** The gateway writes a session's head when it ends the session after the revocation, which it reloads on change, so a head read at once can still be "unsealed". The ACP mismatch evidence (Q92) and the overlay and exec-log digests (PR D, after #1380) are later PRs.
