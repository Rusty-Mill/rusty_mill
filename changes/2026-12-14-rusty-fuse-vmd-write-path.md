---
category: Added
changelog: rusty_fuse gains a Writable trait, and a writable WinFsp mount of the virtualized markdown store takes edits and new files by compare-and-set, keeping refused saves as conflict copies.
---
## 2026-12-14 - Write path for the virtualized markdown backend

- **Added:** `rusty_fuse::Writable` (`write`, `set_len`, `flush`, `finish`, `len`, `create`) with
  `Errno::Conflict`, `FileTooLarge` and `Exists`, and the WinFsp status for each.
- **Added:** `VmdFs::writable`: a save becomes one revision by compare-and-set. A stale save
  becomes a conflict copy beside the document, and content the store cannot hold goes to a
  recovery folder (D1109). Editors' scratch files are never stored.
- **Added:** `rusty_fuse_winfsp::mount_rw`: edit and create through the drive (D1112). Only the
  user who mounted may write; reports stay read-only.
- **Added:** `mount_vmd --write`. Without it the example stays read-only.
- **Added:** `MemFs` takes writes, and `assert_writable` holds the shared write assertions.
- **Added:** `docs/projects/rusty_fuse/writable-mount.md`, the design and gates.
- **Known limitations:** no delete, rename or mkdir yet (card #1795).
