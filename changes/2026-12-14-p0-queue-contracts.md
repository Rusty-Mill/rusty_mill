---
category: Added
changelog: Document P0 queue-correlation feasibility and qualify synthetic receipt outcomes offline.
---
## 2026-12-14 - Queue correlation P0

- **Added:** source-to-field matrix, UNKNOWN verdicts for historical intent/entry and entry/group joins, and eleven synthetic qualification rows using existing offline entry points.
- **Corrected:** lost acknowledgment/external re-entry retain a valid ledger intent; SQLite backup/restore replays retained history from a checkpoint predating delivery. Missing, malformed and unknown evidence remain distinct. Full-history loss stays unknown.
- **Validation:** exact-scope positive controls, fail-closed unknowns, pending/restart/lost acknowledgment, prospective discovery and conflicting receipt tests. No live path or policy change.
