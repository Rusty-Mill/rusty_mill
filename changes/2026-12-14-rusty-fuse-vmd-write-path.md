---
category: Added
changelog: A writable WinFsp mount of the virtualized markdown store (edit, create, delete, rename, move) keeps refused saves as conflict copies; SqliteStore moves to format 2 on its first read-write open, after copying the database to .v1.bak.
---
## 2026-12-14 - Write path for the virtualized markdown backend

- **Added:** `rusty_fuse::Writable` (`write`, `set_len`, `flush`, `finish`, `len`, `create`,
  `mkdir`, `unlink`, `rmdir`, `rename`) with `Errno::Conflict`, `FileTooLarge`, `Exists` and
  `NotEmpty`, and the WinFsp status for each.
- **Added:** `VmdFs::writable`: a save becomes one revision by compare-and-set. A stale save
  becomes a conflict copy beside the document, and content the store cannot hold goes to a
  recovery folder (D1109). Editors' scratch files are never stored.
- **Added:** `DocStore::delete` and `move_all`, on the memory and SQLite stores (D1110).
- **Added:** `rusty_fuse_winfsp::mount_rw` and `mount_vmd --write` (D1112). Only the user who
  mounted may write; reports stay read-only. Without `--write` the example stays read-only.
- **Changed:** `SqliteStore` format 2. A read-write open migrates a format 1 database after
  copying it to `<database>.v1.bak`. Read-only opens read both. Older builds refuse format 2.
- **Added:** the `vmd_history` example and `SqliteStore::records`, `removed`, `revision` and
  `restore`: older and deleted versions, outside the mounted drive (D1111).
- **Added:** `docs/projects/rusty_fuse/writable-mount.md`.
