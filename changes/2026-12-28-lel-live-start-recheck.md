---
category: Changed
changelog: The Hive live-start script rechecks the commit, pins, token and gateway after the typed RUN and verifies its helper before sourcing it.
---
## 2026-12-28 - Live-start script: recheck after RUN, verified helper

- **Changed:** `2029-hive-live-start.sh` checks the reviewed commit, clean tree, pinned files, token file form and gateway listener again after `RUN` and before the first Board write, and sources its helper only if it matches `LEL_LIB_SHA256`. Fake-only tests cover the delayed confirmation.
- **Known limitations:** not run on Hive.
