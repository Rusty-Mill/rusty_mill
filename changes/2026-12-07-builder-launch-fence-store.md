---
category: Added
changelog: Orch keeps a launch fence record per builder session in a new table, with the pure fence check and the reconciler's decisions (not wired in yet).
---
## 2026-12-07 - Builder launch fence: record, check and reconciler decisions (card #1635)

- **Added:** `orch_lens::launch` (the `Launch` record, `Launch::fence`, `reconcile`, `abort`) and a new `builder_launch` table in orch-store (`builder-launch.mmap`, schema tag `rusty_orch::BuilderLaunchRecord::v1`), with `load_builder_launches` and `save_builder_launches`. The `builder_session` table and its rows are unchanged. `store migrate` carries the new table.
- **Known limitations:** nothing writes or reads the new table yet. The launcher is not fenced and the reconciler's effects (release the slot, revoke credentials, ask the mux) are not built; that wiring is the next PR, then the orchestrator's re-run command.
