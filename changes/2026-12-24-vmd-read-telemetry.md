---
category: Added
changelog: rusty_vmd counts reads per path (no content, no reader) in the reports database, for the go/no-go rule.
---
## 2026-12-24 - rusty_vmd: privacy-safe read telemetry

- **Added:** `ReadLog` port (`record_read`, `read_counts`), `MemReadLog`, `Vmd::open_logged`, and `SqliteReports` as a `ReadLog` with a `read_count` table (path, reads, last read time). Only well-formed paths are accepted. A failed read is not counted and a failing log never loses the body (Mill Board #1963).
- **Changed:** the reports database is format 2. A format 1 file is copied to `<path>.v1.bak` (never more readable than the original), then gains the empty table; older builds refuse a format 2 file.
- **Known limitations:** a count saturates at i64::MAX; callers (mount, MCP) must call `open_logged`; wiring them is not part of this change. A format 1 file opened read-only has no counts table.
