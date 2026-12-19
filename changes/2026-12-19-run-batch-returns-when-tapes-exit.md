---
category: Fixed
changelog: rusty_bullet run_batch.ps1 returns when rb_run_tapes exits instead of waiting for the game it started.
---
## 2026-12-19 - run_batch.ps1 no longer waits for the game (card #162)

- **Fixed:** `run_batch.ps1` ran `rb_run_tapes` with `&`, which also waits for every process that inherited its output pipe (RLBot core and the game). It now starts `rb_run_tapes` with its output in a file (echoed live) and returns when that one process exits. Test: `test-run-batch.ps1` case `lingering`.
- **Known limitations:** The cause is inferred, not reproduced: no game here, and not yet confirmed on the game machine (#193 or #200). The game is still left running after a batch; stopping it needs an ownership proof, and `Get-RlOwnedBootstrap` refuses games core launched through Epic.
