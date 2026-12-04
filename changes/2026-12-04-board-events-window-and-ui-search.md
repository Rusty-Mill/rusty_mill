---
category: Added
changelog: Mill Board `board_events` takes a `since`/`until` time window, and the web UI gets a search box (card number, title, tag, claim holder, column, project).
---
## 2026-12-04 - Mill Board: events time window and UI search (#1679, #1682)

- **Added:** `board_events` accepts `since` (inclusive) and `until` (exclusive) as Unix ms, an RFC 3339 UTC time or an age such as `2d`. Events stay oldest first, `after`/`limit`/`tail` behave as before, and the cursor is still the last event returned.
- **Added:** the web UI filter bar has a search box: `1679` or `#1679` (card number), words (title and tags), `tag:`, `by:`, `in:`, `project:`, `id:`. Terms combine, and the query is kept in the address as `?q=`.
- **Known limitations:** a windowed read scans the log from `after` (or its start) up to the window; the log is in commit order, so the scan stops at the first event past `until`. The search matches the fields a board summary carries (not card bodies).
