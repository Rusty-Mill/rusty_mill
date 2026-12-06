---
category: Added
changelog: Forgejo pilot bridge script copies GitHub merge-queue enqueues to the shadow Forgejo repo.
---
## 2026-12-04 - Forgejo pilot bridge, first slice

- **Added:** `.github/scripts/forgejo_pilot_bridge.py` (card #1672). One read-only pass over GitHub's merge queue; for each new enqueue it mirrors `main` to Forgejo `github/main` and `shadow/main`, pushes the PR head to `shadow-pr/<attempt>`, opens a Forgejo PR against `shadow/main` and records the attempt in a state file. It never writes to GitHub, and tokens reach git through the environment, not command lines.
- **Added:** A provenance gate in the bridge: only same-repo PRs by authors on a trusted list (a file in the bridge user's home, outside the repository) are copied. Forks, other authors and entries missing the author or fork flag are recorded as `excluded` with a reason and never pushed.
- **Added:** The bridge refreshes the mirrored `main` (`github/main`, `shadow/main`) on every pass when GitHub `main` moved, pushes only the exact queued head (a moved head is skipped unrecorded), recovers an already-created shadow PR instead of creating a duplicate, and refuses any write target but the shadow repository on a loopback or private Forgejo address, so it cannot write to GitHub or another repository.
- **Added:** The provenance decision is bound to the queue entry's own `headCommit`, not the PR's current head: the PR head must equal that commit or be one of its parents, else the entry is excluded as `unverifiable`. An entry with no head commit yet is deferred and never copied.
- **Known limitations:** `forgejo_pilot_compare.py` does not yet read `excluded` records, so coverage counting them is still to wire in. It does not enqueue on the shadow queue or record outcomes; both wait for the queue service check. The GraphQL `baseCommit` and `headCommit` fields exist in the live schema (checked 2026-12-04) and were read from one real entry (2026-12-05): `headCommit` is the merge-group commit and the PR head is its second parent. Only a single-PR group has been seen; batched groups are untested and fail closed if their shape differs. No timer unit is installed on Hive yet.
