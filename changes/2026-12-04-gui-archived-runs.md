---
category: Added
changelog: rusty-mux-gui palette lists archived agent runs and replays one read-only (card #1570, gui-design D112).
---
## 2026-12-04 - Archived runs in the GUI palette

- **Added:** a palette action "Archived runs" (card #1570, mux C84 GUI part, gui-design D112). It shows only when the server grants `Features::ARCHIVE_REPLAY` and turns the palette into a sub-list of `ArchiveList` rows, newest first: the label (or "Run {id}") and "#card · exit N · age", with "sensitive" in words. Typing filters; Enter sends `ArchiveReplay` for the window shown and closes once the server opens it; a refusal stays on the list with the server's text; Esc goes back to the actions. No new wire.
- **Known limitations:** no paging past the server's first 1000 rows (a last row points to `rusty-mux-ctl archive list`); a refusal shows without the info glyph; no switcher section or session-overview link yet (gui-design Q95). The replay opens at 80x24 and takes its tile's size once laid out.
