---
category: Added
changelog: vmd_transfer example imports a folder of markdown notes into the mountable document store and exports them back.
---
## 2026-12-15 - Get notes in and out of the writable mount's store

- **Added:** `vmd_transfer` (example of `rusty_vmd_sqlite`): `import <folder> <db>` and `export <db> <folder>` of plain `.md` files. Import creates the database if missing, refuses a non-store, stores only changed files (one new revision each) and never touches the folder. Export never overwrites a differing file or deletes anything. Skips (not `.md`, links, `reports`) and refusals (not UTF-8, over 64 MiB, bad names) are listed, with a summary line; any refusal gives a failing exit status. `rusty_vmd_files` is a dev-dependency only.
- **Known limitations:** import lets the folder win over edits made through the mount since the last import (the old version stays in history). Links and names that are not valid text in subfolders deeper than 32 levels are not read. Offline: close the mount first.
- **Transfer safety:** Import checks the resolved database path before a writable open and refuses unresolved links. Export streams one document at a time through the confined file store, without staging a batch or walking the full output tree repeatedly.
