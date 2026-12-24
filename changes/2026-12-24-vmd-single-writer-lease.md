---
category: Added
changelog: rusty_vmd_sqlite: SqliteStore::open_leased gives one cooperative writer per database file; a second opener is read-only. Not an unconditional guarantee.
---
## 2026-12-24 - rusty_vmd_sqlite single-writer lease

- **Added:** `SqliteStore::open_leased` returns the store and an `Access`. The first opener holds an exclusive OS lock on `<db>.lock` and may write; others get a read-only store whose writes fail, never overwrite. The OS drops the lock when its holder crashes, so no heartbeat is needed. Per-path compare-and-set remains the backstop.
- **Known limitations:** cooperative callers and unchanged file identity only; a name swapped for an alias after the final recheck is not fenced. Mounts must not rely on this as unconditional until owner review. `open` does not take the lease; mounts must call `open_leased` (wiring is follow-up). Refuses a hard-linked database (Unix) and a dangling symlink. Needs a filesystem with working advisory locks.
