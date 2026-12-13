---
category: Added
changelog: rusty_fuse_winfsp gains mount_ro, a read-only WinFsp mount of a rusty_fuse backend (Mill Board #1590).
---
## 2026-12-13 - Read-only WinFsp mount for rusty_fuse

- **Added:** `rusty_fuse_winfsp::mount_ro` mounts a `Filesystem` backend read-only on a drive
  letter or directory, binding WinFsp at run time behind the `winfsp` feature. No new
  third-party dependency. Mount tests run against a real driver and skip without one.
- **Added:** `docs/projects/rusty_fuse/divergences.md`, the registry of where the mount differs
  from NTFS and the port.
- **Known limitations:** read-only; names are case-sensitive; symlinks and names Windows cannot
  spell are not shown; refused changes report "access denied"; volume size reads as zero.
