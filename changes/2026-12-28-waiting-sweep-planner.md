---
category: Added
changelog: Pure planner and routine prompt for the waiting-on-you session sweep (card #1870 slice 1); not activated.
---
## 2026-12-28 - Waiting-on-you sweep planner

- **Added:** `docs/projects/waiting/sweep_plan.py`, a pure stdlib planner (sessions, direct session reads and board cards in, actions out), with synthetic fixtures, 22 tests run in CI, and the dry-run-first routine prompt. Follows the approved design (D1280, #2664).
- **Known limitations:** nothing is activated: no routine, no live session enumeration, no Board writes. The credential, claim side effect and session event id prerequisites are still to be proven before slice 2.
