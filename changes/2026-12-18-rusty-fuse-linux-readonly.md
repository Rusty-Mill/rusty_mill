---
category: Added
changelog: rusty_fuse_linux: a read-only Linux FUSE adapter over raw /dev/fuse, with a mount_vmd example for the SQLite document store (card #1888, part 1).
---
## 2026-12-18 - rusty_fuse_linux: read-only Linux mount

- **Added:** `rusty_fuse_linux`, serving any `rusty_fuse::Filesystem` to the kernel over raw `/dev/fuse` with no libfuse and no external crate: sans-IO codec, request loop on four threads, a `Mounter` seam with `Fusermount3` (default) and `DirectMount` (root `mount(2)`), and the `mount_vmd` example for the virtualized markdown store.
- **Known limitations:** read-only; writes follow in a second PR (D1109 to D1111). The `fusermount3` path is not run by the tests (no helper in CI or the cloud container, OPEN_QUESTIONS Q12). The mount tests need root and `/dev/fuse` and skip otherwise.
