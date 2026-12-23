---
category: Added
changelog: rusty_orch_board_watch: a keyless, opt-in watcher that runs a command for each approved Ready card (#1892).
---
## 2026-12-22 - orch board watcher (card #1892, slice 1)

- **Added:** `rusty_orch_board_watch` polls Mill Board's Ready column and runs COMMAND with the card number in `RUSTY_BOARD_CARD` for the lowest-numbered card that is unclaimed, tagged `design-approved`, free of `needs-nano`/`gate:owner`/`parked`/`blocked`, and has every dependency Done. One run at a time, `--dry-run`, `--once`. It only reads the board; the board token is read from a file per poll and removed from COMMAND's environment. It skips paused/archived projects, re-reads each card (column, claim, tags, deps) just before launching, follows board_list pages, holds a per-`--state` lock so one watcher runs, and records started cards and the running pid so a restart neither relaunches a card nor runs two commands at once (Linux).
- **Known limitations:** COMMAND is meant to be `rusty_orch builder start --card N` (chosen by Nano 2026-12-22), which is not built yet, so nothing starts a paid run from this slice alone. The approval check is the tag only; a `card_approve` record under Nano's identity is not checked (Q2 open). The board has no revision-fenced claim for a reader, so COMMAND (the orchestrator's atomic claim) is the final fence.
