---
category: Changed
changelog: Forgejo pilot design and setup docs now target Hive with two isolated runners and Quadlet-run server.
---
## 2026-12-04 - Forgejo pilot moves to Hive

- **Changed:** `docs/design/forgejo-pilot.md` and `forgejo-pilot-setup.md` name Hive as the pilot host instead of BaileyAi (card #1681). Forgejo and PostgreSQL run as rootless Quadlets with named volumes; two runners, one job slot each, run as a dedicated `forgejo-ci` user in rootless Podman with memory and CPU caps. Isolation choice and the trigger for moving to a VM are recorded in the design note.
- **Known limitations:** Docs only; nothing is installed yet. Hive's core count and free disk are unconfirmed, and keys marked *(check)* in the setup page need confirming against `forgejo-runner generate-config`.
