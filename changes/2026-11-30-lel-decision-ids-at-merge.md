---
category: Changed
changelog: Let Em Loose decision entries use pending `D~key` ids that are numbered when the PR is queued, so open PRs no longer collide on D-numbers.
---
## 2026-11-30 - Let Em Loose decision ids are assigned at merge

- **Changed:** a PR writes new `DECISIONS.md` entries as `D~<key>`; `.github/scripts/lel_decisions.py stamp` assigns the next free `D<n>` just before queueing and rewrites every reference. CI rejects duplicate ids, and pending ids in the merge queue.
- **Known limitations:** appending at the end of the same file can still give a plain git conflict; `stamp` after merging main resolves the numbering part.
