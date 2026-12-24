---
category: Added
changelog: Rocket League report of the sim fidelity gaps that bound input recovery: per-regime one-step and four-tick error, drift versus one-step, input separability (card #211).
---
## 2026-12-24 - Sim fidelity gaps for input recovery

- **Added:** `rusty_bullet/docs/research/SIM-FIDELITY-GAPS-FOR-INPUT-RECOVERY.md`: one-step and four-tick re-anchored error (median, p95) for car and ball by regime (ground, air, dodge, air roll, boost, wall) over the human excerpts, the human raw clips and the tape-bot fixtures; long-run drift against one-step error; whether neighbouring inputs (steer 0.5 against 0.6, one byte steps) can be told apart, with the calculation; and ten gaps that block recovery with the backlog item each belongs to.
- **Known limitations:** read-only, no sim change. Replay state quantization is not measured, so every floor is a lower bound for replays. The instrument is a scratch example kept in the note's appendix, not committed as code.
