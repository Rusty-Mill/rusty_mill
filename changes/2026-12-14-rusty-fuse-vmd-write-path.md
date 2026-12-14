---
category: Added
changelog: rusty_fuse gains a Writable trait, and rusty_fuse_vmd can take compare-and-set writes to existing documents at the port level (no mount writes yet).
---
## 2026-12-14 - Write path for the virtualized markdown backend

- **Added:** `rusty_fuse::Writable` (`write`, `set_len`, `flush`) with `Errno::Conflict` and
  `Errno::FileTooLarge`, and the WinFsp status for each.
- **Added:** `VmdFs::writable`: writes to existing documents become one revision on flush or
  release, by compare-and-set. A stale or non-text save is refused and kept in memory (card #1795).
- **Added:** `MemFs` takes writes, and `assert_writable` holds the shared write assertions.
- **Added:** `docs/projects/rusty_fuse/writable-mount.md`, the design and gates.
- **Known limitations:** no adapter writes through a mount yet; no create, delete, rename or
  mkdir; refused saves are held only while the process runs.
