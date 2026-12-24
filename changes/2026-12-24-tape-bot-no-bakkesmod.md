---
category: Added
changelog: rb_run_tapes --no-bakkesmod (run_batch.ps1 -NoPlugin) captures tape runs from RLBot core's game packets, with no BakkesMod.
---
## 2026-12-24 - Tape bot runs without BakkesMod

- **Added:** `rb_run_tapes --no-bakkesmod`, and `run_batch.ps1 -NoPlugin`, build each capture from the game packets RLBot core sends, using the #1990 `Recorder`. No BakkesMod, no plugin, no preflight, no job files; core launches the game for the match.
- **Captures:** the packet capture is written to `<capture>.partial` and renamed only when the run completes.
- **Known limitations:** prototype. One live `pogo` run on Beast scored car error 11.2 mean / 15.8 max uu against 2.4 / 4.4 for the plugin capture, with 468 frames against 589: core's packets are coarser than the plugin's frames. Car input is written as unrecovered. Not yet run for all scenarios or repeated.
- **Added (spike):** `rb_rl_capture --open <command>` sends one console command to the game after its first message (how RLBot core loads a map without a menu), then records as usual.
