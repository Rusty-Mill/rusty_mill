---
category: Added
changelog: Design note scoping a shadow Forgejo pilot for rusty_mill CI and merge queue (card #1672); no code or settings change.
---
## 2026-12-02 - Forgejo pilot scope (card #1672)

- **Added:** `docs/design/forgejo-pilot.md` recommends a two-week shadow pilot of Forgejo 15 LTS on BaileyAi with Linux runners and the gitea-mq merge queue, with resource limits, GitHub dependencies to bridge, pass marks, rollback and one decision for Nano.
- **Known limitations:** design only. Windows runner support in forgejo-runner is unverified.
