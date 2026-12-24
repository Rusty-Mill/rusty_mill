---
category: Added
changelog: rusty_fuse Linux adapter honours attribute and name TTLs and drops them on a backend change event.
---
## 2026-12-24 - rusty_fuse: attribute and entry TTLs with invalidation

- **Added:** `Filesystem::attr_ttl` (default zero) sets how long the kernel may cache `getattr` and `setattr` answers; the Linux session used a hard-coded zero, so every `stat` reached the backend. `Mount::invalidator()` returns an `Invalidator` whose `inode` and `entry` calls send `FUSE_NOTIFY_INVAL_INODE` and `FUSE_NOTIFY_INVAL_ENTRY`, so a backend's change event drops stale cache at once. Mount tests prove a cached answer is served, then dropped after invalidation.
- **Known limitations:** the WinFsp adapter still sets all timeouts to zero (card #1941 continues there). Default behaviour is unchanged: nothing is cached unless a backend raises a TTL.
