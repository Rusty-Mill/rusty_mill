---
category: Fixed
changelog: rb-verify reports captures with missing ticks as INCOMPLETE, and the tape bot's bridge batch refuses multi-car scenarios.
---
## 2026-12-28 - Tape bot: incomplete captures and multi-car tapes

- **Fixed:** `run_bridge_batch.ps1` stops before launching anything if a scenario has more than one car (it drives only car 0). `rb-verify`, `results.md` and `score_dir.py` show how many scenario ticks a capture lacks.
- **Known limitations:** errors are still computed over the recorded ticks; plugin captures with their known hole show as incomplete.
