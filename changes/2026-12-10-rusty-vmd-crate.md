---
category: Added
changelog: Added rusty_vmd, the virtualized markdown core: authored documents and rendered views behind one storage port.
---
## 2026-12-10 - rusty_vmd: virtualized markdown core (Mill Board #1589)

- **Added:** `crates/libs/storage/rusty_vmd`. `DocStore` port (versioned authored documents, compare-and-set writes, `read_at`), a separate `ReportStore` (read-only reports and pushed snapshots), `Source` trait, pure `render` over `rusty_jinja`, and `Vmd`, the one projection a mount, editor or MCP server uses (`open`, `write`, `list`, `describe`, `etag`, `refresh`). Reports live under the reserved `reports/` prefix (the exact `reports` root is reserved too); the read-only bit comes from the path, not a document kind. One segment-aware rule, `conflicts`, stops a path being both file and directory (`PathConflict`) in documents and in reports, in either insertion order. `MemStore` is the reference adapter. Views read from pushed snapshots, never live calls. No new third-party dependencies (`rusty_jinja`, `rusty_json`, `rusty_sha2`, `rusty_hex`).
- **Added:** a `virtualized_markdown` row in `docs/projects/millwright/PRIORITIES.md` (High, Nano 2026-12-10).
- **Known limitations:** no persistent adapter yet (SQLite and file adapters are next; no `watch` on the port yet), no Source adapters for remind-me or Mill Board, no MCP surface and no mount (#1590). Single writer is the caller's job until the SQLite adapter adds a lock.
