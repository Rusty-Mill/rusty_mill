---
category: Added
changelog: rb_rl_capture records an offline Rocket League session in the capture format from the -rlbot socket, with no BakkesMod (card #1990).
---
## 2026-12-24 - Capture recorder on the -rlbot connection

- **Added:** `rb_rl_game_bridge::Recorder` and the `rb_rl_capture` binary turn the game's ticks into ADR-0005 capture lines (the BakkesMod plugin's format), offline only.
- **Known limitations:** a human car's input is recorded as unrecovered (`PlayerInputChange` is not decoded); not yet compared with a plugin capture on a game machine.
