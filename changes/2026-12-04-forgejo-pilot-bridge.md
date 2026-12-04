---
category: Added
changelog: Forgejo pilot bridge script copies GitHub merge-queue enqueues to the shadow Forgejo repo.
---
## 2026-12-04 - Forgejo pilot bridge, first slice

- **Added:** `.github/scripts/forgejo_pilot_bridge.py` (card #1672). One read-only pass over GitHub's merge queue; for each new enqueue it mirrors `main` to Forgejo `github/main` and `shadow/main`, pushes the PR head to `shadow-pr/<attempt>`, opens a Forgejo PR against `shadow/main` and records the attempt in a state file. It never writes to GitHub, and tokens reach git through the environment, not command lines.
- **Known limitations:** It does not enqueue on the shadow queue or record outcomes; both wait for the queue service check. The GraphQL `baseCommit` field exists in the live schema (checked 2026-12-04) but has not been read from a real queue entry. No timer unit is installed on Hive yet.
