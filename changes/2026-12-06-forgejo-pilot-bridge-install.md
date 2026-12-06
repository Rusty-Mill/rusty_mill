---
category: Changed
changelog: Forgejo pilot runbook cleared to install the bridge, with install and timer steps.
---
## 2026-12-06 - Forgejo pilot: bridge install runbook

- **Changed:** `docs/design/forgejo-pilot-setup.md` drops the "blocked" notice now that the bridge with its provenance gate (#2110) and the `excluded` report (#2133) have merged, and adds section E (steps 21 to 24): fetch the script pinned to #2110's merge commit, write the trusted-author list outside the repository, a hand-run dry check, then a one-minute systemd timer. `docs/design/forgejo-pilot.md` marks the gate implemented.
- **Known limitations:** Section E is untested on Hive until run. The gate is covered by synthetic tests and one real queue entry only. The bridge does not enqueue on the shadow queue or record outcomes yet.
