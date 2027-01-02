---
category: Added
changelog: Read-only rusty_fuse WinFsp mounts can reuse name and attribute replies until a backend watch event or TTL expiry.
---
## 2027-01-02 - Opt-in metadata caching for read-only WinFsp mounts

- **Added:** Backends can set short or long metadata lifetimes and revoke stale replies on the next query by reporting the age of their latest change.
- **Known limitations:** The default remains uncached. Writable mounts bypass the cache, and backends supply their own watch events.
