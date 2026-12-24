---
category: Changed
changelog: rusty_orch_board_watch refuses live launches off Linux and stays blocked when it cannot prove its last command exited (#1892).
---
## 2026-12-23 - board watcher fails closed on unknown restart identity (card #1892)

- **Changed:** a record that cannot prove the last command exited (unreadable or malformed pid record, identity unreadable at launch) keeps the watcher blocked until an operator clears the state's `pid` file; only a confirmed exit or a pid now owned by another process frees it. Live launches are Linux only; the binary exits 2 elsewhere unless `--dry-run`.
- **Changed:** a launch writes a durable `pending` mark before it spawns (no spawn if that write fails) and replaces it by the command's pid, start time and boot id after; a crash, a failed write or an unreadable identity leaves the mark and the watcher blocked. Only "no such process" counts as an exit; any other probe error, a malformed record or a failed `try_wait` blocks. The library `start` refuses off Linux.
- **Changed:** the started card is appended (and synced) to the history before the mark is replaced by the identity, so a failure in between never frees a card to launch twice; an unreadable or malformed history stops the watcher at startup. Identity records need a non-zero pid and a canonical lowercase UUID boot id. `start` refuses while a command may still be running instead of overwriting the mark.
- **Known limitations:** a `pending` mark is cleared by an operator (delete `<state>/pid` after checking the card); the final revision-fenced claim and hold check remain the orchestrator's (slice 2).
