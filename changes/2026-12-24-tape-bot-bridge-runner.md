---
category: Added
changelog: run_bridge_batch.ps1 captures tape scenarios through rb_rl_bridge with no BakkesMod and no RLBot core; rb_rl_bridge gains --open, --capture and --stop-after.
---
## 2026-12-24 - Tape runs through rb_rl_bridge (no BakkesMod, no core)

- **Added:** `rb_rl_bridge --open <console command>` (loads the match the way RLBot core does, no menu input), `--capture FILE` (one frame per physics tick, with each bot's own input) and `--stop-after SECS`; `LinkBackend::with_capture` / `with_open_command`; `tools/rb_tape_bot/run_bridge_batch.ps1`, which runs a scenario through the bridge with a fresh Epic launch per run and scores it with `run_batch.ps1 -ScoreOnly`.
- **Captures:** `rb_rl_bridge --capture` now needs `--stop-after`, writes `FILE.partial`, and renames it to `FILE` only if the run lasted that long with frames still arriving; otherwise it exits non-zero, which `run_bridge_batch.ps1` now honours. `rb_rl_capture` follows the same rule.
- **Known limitations:** prototype. Offline Epic on Windows only; one game launch per run (about 1.5 minutes). All eleven scenarios now score with lag 0 to 3, but wavedash_early (about 600 uu mean error), car_over_ball (38 uu car, 75 uu ball) and one wavedash_mid run (453 uu) are far off, and hard_landing_nose_first and speed_flip are not repeatable run to run.
- **Changed:** `rb_tape_bot` starts the tape at the first packet that shows the car at the scenario start (it waits up to 240 frames), instead of one frame after sending the state; `rb-verify` accepts a capture that begins up to two ticks after the start, aligning on the prediction.
