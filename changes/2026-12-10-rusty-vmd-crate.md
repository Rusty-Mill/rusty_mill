---
category: Added
changelog: Added rusty_vmd, the virtualized markdown core: authored documents and rendered views behind one storage port.
---
## 2026-12-10 - rusty_vmd: virtualized markdown core (Mill Board #1589)

- **Added:** `crates/libs/storage/rusty_vmd`. `DocStore` port (versioned documents, compare-and-set writes, time-travel reads), `SnapshotStore`, `Source` trait, pure `render` over `rusty_jinja`, and `Vmd`, the one surface a mount or MCP server uses (`open`, `write`, `list`, `describe`, `etag`, `refresh`). `MemStore` is the reference adapter. Views read from pushed snapshots, never live calls. No new third-party dependencies (`rusty_jinja`, `rusty_json`, `rusty_sha2`, `rusty_hex`).
- **Added:** a `virtualized_markdown` row in `docs/projects/millwright/PRIORITIES.md` (Normal).
- **Known limitations:** no persistent adapter yet (SQLite and the file adapter are next), no Source adapters for remind-me or Mill Board, no MCP surface and no mount (#1590). Single writer is the caller's job until the SQLite adapter adds a lock.
