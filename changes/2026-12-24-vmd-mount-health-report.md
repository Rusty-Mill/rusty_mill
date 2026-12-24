---
category: Added
changelog: A writable vmd mount lists reports/mount-health.md naming refused saves, conflict copies and recovery files.
---
## 2026-12-24 - rusty_fuse_vmd: mount health report

- **Added:** a writable mount shows a read-only `reports/mount-health.md` once a save was refused, a conflict copy exists or the recovery folder has files, so a refused save at close is no longer invisible (card #1960). `mount_vmd` prints an alert at unmount when a save was refused.
- **Fixed:** a conflict on a conflict copy is saved as a copy of the original, not `name (conflict, …) (conflict, …)`.
- **Known limitations:** the report is built on read from this mount's record, so saves refused by an earlier mount appear only as the conflict copies and recovery files they left. Its time is the Unix epoch. Tested on Linux with MemStore, SQLite and files; not on a WinFsp mount.
