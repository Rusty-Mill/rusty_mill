---
category: Added
changelog: rusty_fuse_linux: a Linux FUSE adapter over raw /dev/fuse, read-only or writable, with a mount_vmd example for the SQLite document store (card #1888).
---
## 2026-12-18 - rusty_fuse_linux: Linux mount of the document store

- **Added:** `rusty_fuse_linux`, serving any `rusty_fuse::Filesystem` (`mount_ro`) or `Writable` (`mount_rw`) to the kernel over raw `/dev/fuse` with no libfuse and no external crate: sans-IO codec, request loop on four threads, a `Mounter` seam with `Fusermount3` (default) and `DirectMount` (root `mount(2)`), and the `mount_vmd` example. Writes follow the rulings of the Windows mount (D1109 to D1111): one commit per close or fsync, stale saves become conflict copies and are reported to the program as `EBUSY`, delete and rename are recoverable.
- **Known limitations:** the `fusermount3` path is not run by the tests (no helper in CI or the cloud container, OPEN_QUESTIONS Q12). The mount tests need root and `/dev/fuse` and skip otherwise. No real editor has been traced against the mount. Mode, owner and time changes are accepted and ignored.
