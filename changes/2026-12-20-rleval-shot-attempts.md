---
category: Added
changelog: replay-scoring gains a shot-attempts detector (`attempts`, `attempts-v1`) so xG can be computed over Spire-style attempts, not only scoreboard shots.
---
## 2026-12-20 - Shot attempts detector for Spire-parity xG

- **Added:** `replay_scoring::attempts` with `AttemptConfig` (versioned `attempts-v1`), `attempts()` and `xg_total()`. Attempts are every scoreboard shot plus any touch that sends the ball goalward fast and accurately enough. `extract` is unchanged, so the scoreboard version stays available.
- **Known limitations:** thresholds are untuned first guesses, and the Spire comparison set is not in this repository, so the xG ratio to Spire is not yet measured. On the two sample replays attempts raise xG (4.68 to 8.91, 3.89 to 6.43) because the model is fitted on scoreboard shots; it needs a refit on attempts.
