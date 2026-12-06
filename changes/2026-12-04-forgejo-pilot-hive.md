---
category: Changed
changelog: Forgejo pilot design and setup docs now target Hive with two isolated runners and Quadlet-run server.
---
## 2026-12-04 - Forgejo pilot moves to Hive

- **Changed:** `docs/design/forgejo-pilot.md` and `forgejo-pilot-setup.md` name Hive as the pilot host instead of BaileyAi (card #1681). Forgejo and PostgreSQL run as rootless Quadlets with named volumes; two runners, one job slot each, run as a dedicated `forgejo-ci` user in rootless Podman with memory and CPU caps. Isolation choice and the trigger for moving to a VM are recorded in the design note.
- **Changed:** The setup page now records what ran on Hive on 2026-12-04: disk prep (pilot volume), Forgejo reachable on Hive's LAN address with the firewall closed, an `nft` guard keeping job containers off the LAN, two registered runners with separate cache directories, and a corrected runner start (`DOCKER_HOST` in the unit, `docker_host` never set).
- **Known limitations:** The bridge credential (steps 19 and 20) and workflow porting are not done. Jobs cannot use the runners' cache server until the workflow port decides between opening a port and a local `sccache`.
- **Changed:** The cohort procedure states a provenance prerequisite: only same-repo PRs by trusted authors may be copied to Forgejo or run on Hive. This is a requirement, not a deployed gate; the pilot is blocked until the bridge (#2110) enforces it and the report accepts `excluded` records.
