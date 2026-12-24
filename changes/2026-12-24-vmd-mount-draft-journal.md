---
category: Added
changelog: rusty_fuse_vmd journals unsaved drafts so a killed writable mount keeps them; the next mount saves them or makes a conflict copy.
---
## 2026-12-24 - Draft journal for the vmd writable mount

- **Added:** `WritableVmdFs::with_journal` and `recover_drafts` (card #1954). Unsaved drafts are appended to one file each; a killed mount leaves them and the next `mount_vmd --write` replays them through the ordinary compare-and-set save, or a conflict copy if the document changed. No new database file.
- **Known limitations:** plain files in `<recovery>.journal`, not a table in the docs database (that would be a format 3 change); records are not synced, so a power loss can lose the tail. Not run against a real kill of a mounted drive yet.
