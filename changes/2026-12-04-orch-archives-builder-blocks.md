---
category: Added
changelog: rusty_orch archives a stored or failed builder session's mux block through a new `rusty-mux-ctl own` `archive` op (card #1570).
---
## 2026-12-04 - Finished builder runs are archived

- **Added:** `rusty-mux-ctl own` takes `{"op":"archive","block":…,"card":…,"label":…,"why":…}`, sent as the existing `ArchiveBlock`; it asks for `Features::ARCHIVE` and refuses the op itself when the server lacks it (rusty_term D453). No new wire message or bit.
- **Added:** `rusty_orch builder` archives the builder block when a session ends `stored` or `failed` (Nano, 2026-12-04, rusty_term D450), with label = end state, card = `<task>/<claim>/<n>`, and why naming the candidate, and closes the `acp.log` viewer. An `aborted` session, or a refused archive, leaves the builder held as before.
- **Known limitations:** the label is the end state, not the good/bad label (that comes with its own slice; rusty_term Q123); no evidence links travel with the record.
