---
category: Added
changelog: Mill Board `board_events` takes a `since`/`until` time window (Unix ms, RFC 3339 UTC or an age like 2d).
---
## 2026-12-04 - Mill Board: board_events time window (#1679)

- **Added:** `board_events` accepts `since` (inclusive) and `until` (exclusive) as Unix ms, an RFC 3339 UTC time or an age such as `2d`. Events stay oldest first, `after`/`limit`/`tail` behave as before, and the cursor is still the last event returned.
- **Known limitations:** a windowed read scans the log from `after` (or its start); the log is in commit order, so the scan stops at the first event past `until`.
