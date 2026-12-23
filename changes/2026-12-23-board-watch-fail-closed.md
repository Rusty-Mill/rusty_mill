---
category: Changed
changelog: rusty_orch_board_watch refuses live launches off Linux and stays blocked when it cannot prove its last command exited (#1892).
---
## 2026-12-23 - board watcher fails closed on unknown restart identity (card #1892)

- **Changed:** a record that cannot prove the last command exited (unreadable or malformed pid record, identity unreadable at launch) keeps the watcher blocked until an operator clears the state's `pid` file; only a confirmed exit or a pid now owned by another process frees it. Live launches are Linux only; the binary exits 2 elsewhere unless `--dry-run`.
- **Known limitations:** the final revision-fenced claim and hold check remain the orchestrator's (slice 2).
