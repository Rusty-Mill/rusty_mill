---
category: Added
changelog: rusty_fuse_vmd serves a virtualized markdown store read-only, and the mount_vmd example mounts a SQLite store on Windows through WinFsp.
---
## 2026-12-13 - Read-only mount of the virtualized markdown store

- **Added:** `rusty_fuse_vmd`, a read-only `rusty_fuse::Filesystem` over `rusty_vmd`: documents at
  their paths, rendered reports under `reports/`. A store that cannot be read is an error, not a
  missing file, and a change in the store shows on the next open.
- **Added:** `cargo run -p rusty_fuse_winfsp --example mount_vmd` mounts a SQLite store on a drive
  letter or directory (card #1590, D1096).
- **Added:** `assert_text_fixture` in `rusty_fuse_conformance`, for backends that hold only text
  and imply their directories.
- **Fixed:** the WinFsp adapter listed names Windows reads as something else (`a.` opened `a`,
  `NUL` the null device). It now leaves them out and records them.
- **Known limitations:** read-only; writing through the mount is not approved (card #1795). A report
  that cannot render makes the listing of its folder fail; how it should appear is undecided.
