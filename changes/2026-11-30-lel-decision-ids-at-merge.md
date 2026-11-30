---
category: Changed
changelog: Let Em Loose decision entries use pending `D~key` ids that are numbered when the PR is queued, so open PRs no longer collide on D-numbers.
---
## 2026-11-30 - Let Em Loose decision ids are assigned at merge

- **Changed:** a PR writes new `DECISIONS.md` entries as `D~<key>`; `.github/scripts/lel_decisions.py stamp` assigns the next free `D<n>` just before queueing and rewrites every reference. CI rejects duplicate ids, and pending ids in the merge queue.
- **Known limitations:** appending at the end of the same file can still give a plain git conflict; `stamp` after merging main resolves the numbering part.
- **Rollout:** the merge-queue check rejects a new number at or below `main`'s highest, so a branch that still carries its own numbers fails it if this lands first. Either land those branches first (as of 2026-11-30: #2006, #2007 and #2008 carry D275-D282 against `main`'s D289), or convert their new entries to `D~<key>`, merge `main`, and run `stamp` before queueing. Merged decisions are never renumbered and the gate is not relaxed.
