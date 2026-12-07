---
category: Changed
changelog: Forgejo pilot design records what gitea-mq needs from the bridge and a spike plan.
---
## 2026-12-06 - Forgejo pilot: gitea-mq findings

- **Changed:** `docs/design/forgejo-pilot.md` (card #1681) replaces the "checked in week 1" line for gitea-mq with its published behaviour: enqueue by label or auto-merge, test branch `gitea-mq/<pr>`, status-webhook CI results, merge-commit landing, and what that means for the bridge (a separate issue-scoped token to enqueue, a ported workflow triggered on `gitea-mq/**`, a reset race to test) plus a spike plan.
- **Known limitations:** From published docs only; nothing was run. The docs name no tested Forgejo version, so Forgejo 15 support is unproven until the spike.
