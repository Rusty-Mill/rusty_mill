---
category: Added
changelog: rusty_vmd watches reports as well as documents (`Differ::poll_reports`), can push changes from a background thread (`spawn_watch`), and lists stored documents as a `docs` report source (`DocSource`).
---
## 2026-12-14 - rusty_vmd: report watching, pushed changes and a docs source

- **Added:** `Differ::poll_reports` over any `ReportStore`. A report changes with its definition or
  its query rows, not when a refresh only moves the observation time.
- **Added:** `spawn_watch`, which runs a poll on a background thread and sends changes and failures
  down a channel. With a read-only SQLite handle it sees what another writer commits.
- **Added:** `DocSource`, the `docs` source: one `list` op with an optional `prefix`, a row
  `{path, rev, hash, at}` per document.
- **Known limitations:** `spawn_watch` still polls, reading every document each time; there is no
  native SQLite change log. Changes between two polls arrive as one.
