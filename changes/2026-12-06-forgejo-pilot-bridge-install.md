---
category: Changed
changelog: Forgejo pilot runbook cleared to install the bridge, with install and timer steps.
---
## 2026-12-06 - Forgejo pilot: bridge install runbook

- **Changed:** `docs/design/forgejo-pilot-setup.md` drops the "blocked" notice now that the bridge with its provenance gate (#2110) and the `excluded` report (#2133) have merged, and adds section E (steps 21 to 25): fetch the script pinned to #2110's merge commit, write the trusted-author list outside the repository, a non-publishing preflight, a hand-run live pass (each run and the timer need fresh approval), then a one-minute systemd timer. `docs/design/forgejo-pilot.md` marks the gate implemented.
- **Known limitations:** Steps 21 to 24 ran on Hive 2026-12-06 with an empty queue (`copied 0`, mirror branches pushed); the timer in step 25 has not run. The gate is covered by synthetic tests and one real queue entry only. The bridge does not enqueue on the shadow queue or record outcomes yet.
