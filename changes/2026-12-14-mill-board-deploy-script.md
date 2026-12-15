---
category: Added
changelog: Mill Board gets deploy.sh, one script to build a ref, back up, install, health-check and roll back.
---
## 2026-12-14 - Mill Board deploy script

- **Added:** `crates/apps/rusty_mill_board/deploy/deploy.sh` (card #1803) replaces the hand-written deploy prompts: builds a git ref, runs the backup unit first, keeps `rusty_mill_board.prev`, restarts and checks `/health`, and restores `.prev` on failure. `--dry-run` prints every step (it does not fetch, so only local refs resolve).
- **Known limitations:** no separate web build (the UI is embedded in the binary); a schema change still needs the documented backup restore.
