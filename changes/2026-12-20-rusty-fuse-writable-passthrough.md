---
category: Added
changelog: rusty_fuse_passthrough can be made writable (create, write, truncate, flush, mkdir, unlink, rmdir, rename) with PassthroughFs::writable.
---
## 2026-12-20 - rusty_fuse: writable PassthroughFs

- **Added:** `PassthroughFs::writable()` makes the host-folder mirror implement `Writable`. Changes go straight to the host folder; renames keep node ids and open handles.
- **Known limitations:** a mirror is read-only unless asked. It never returns `Conflict`: it holds no copy that can go stale. Writes race a local process that swaps an ancestor for a symlink, as reads already do.
