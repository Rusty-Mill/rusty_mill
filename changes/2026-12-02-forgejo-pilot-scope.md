---
category: Added
changelog: Forgejo shadow-pilot design, BaileyAi setup steps and a pass-mark comparison script for rusty_mill's merge queue (card #1672).
---
## 2026-12-02 - Forgejo pilot scope (card #1672)

- **Added:** `docs/design/forgejo-pilot.md` scopes a two-week shadow pilot of Forgejo 15 LTS on BaileyAi with capped Linux runners and the gitea-mq merge queue: paired queue entries, matched Linux-only pass marks, credential boundary, stop gates and rollback. Nano chose to run it on 2026-12-02.
- **Added:** `docs/design/forgejo-pilot-setup.md`, numbered setup steps for BaileyAi, and `.github/scripts/forgejo_pilot_compare.py`, which pairs the two forges' queue entries and reports the pass marks.
- **Known limitations:** the queue-recording bridge and the Linux workflow copy are not written yet. Windows runner support in forgejo-runner is unverified. Runner config keys marked *(check)* need confirming in the generated config.
