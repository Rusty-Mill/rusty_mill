---
category: Added
changelog: The Wheelhouse Mill Board tab checks the board for changes every 20 seconds while it is shown, and reads again only when something changed.
---
## 2026-12-13 - Wheelhouse Mill Board tab, slice S4

- **Added:** While the tab is shown it asks `board_events` what changed every 20 s through the board client. It re-reads the columns, cards, Needs Nano and Progress only when there are new events or the board lost its cursor, and keeps the last data meanwhile. Hidden, it makes no calls. A failed check keeps the data and says why.
- **Known limitations:** The first check only notes where the event log is; an empty log at that moment is not watched until it has an entry. Not run in a real window.
