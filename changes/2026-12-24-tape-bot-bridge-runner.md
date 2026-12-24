---
category: Added
changelog: run_bridge_batch.ps1 captures tape scenarios through rb_rl_bridge with no BakkesMod and no RLBot core; rb_rl_bridge gains --open, --capture and --stop-after.
---
## 2026-12-24 - Tape runs through rb_rl_bridge (no BakkesMod, no core)

- **Added:** `rb_rl_bridge --open <console command>` (loads the match the way RLBot core does, no menu input), `--capture FILE` (one frame per physics tick, with each bot's own input) and `--stop-after SECS`; `LinkBackend::with_capture` / `with_open_command`; `tools/rb_tape_bot/run_bridge_batch.ps1`, which runs a scenario through the bridge with a fresh Epic launch per run and scores it with `run_batch.ps1 -ScoreOnly`.
- **Known limitations:** prototype. Offline Epic on Windows only; one game launch per run (about 1.5 minutes). One live pass over the eleven scenarios: half_flip, late_dodge, pogo, prompt_dodge and speed_flip score with lag 0; car_over_ball, corner_slide, hard_landing_nose_first and the three wavedash scenarios still fail `rb-verify`'s start match, because the game's message for the state-set tick is batched with the next tick, so no frame is within 5 uu of the start. No repeats yet.
