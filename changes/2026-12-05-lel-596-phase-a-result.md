---
category: Added
changelog: Recorded the first #596 Phase A shadow run. Value scheduling matched event scheduling on the small test task, so Phase A stays open.
---
## 2026-12-05 - Let Em Loose #596: first Phase A shadow run

- **Added:** `596-phase-a-result.md` with run 1 (`phase-a-2`, the #1166 toy, local only, $0). There were 24 shadow rounds: 0 picked different jobs, 2 reordered them, and the values were p50 600, p80 800, max 1200. Also added the record-format decision and open question Q89 on when Phase A is complete.
- **Known limitations:** the task was too small to show divergence. #708 `min_value` stays unset and the D307 weights stay unfrozen until Q89 is settled. AVC denials for the run are not yet checked.
