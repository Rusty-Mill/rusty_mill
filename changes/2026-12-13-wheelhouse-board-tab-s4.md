---
category: Added
changelog: The Wheelhouse Mill Board tab checks the board for changes every 20 seconds while it is shown, and reads again only when something changed.
---
## 2026-12-13 - Wheelhouse Mill Board tab, slice S4

- **Added:** While the tab is shown it asks `board_events` what changed every 20 s through the board client. It re-reads the columns, cards, Needs Nano and Progress only when there are new events or the board lost its cursor, and keeps the last data meanwhile. Hidden, or under a settings page or menu, it makes no calls (`ExternalTab::covered` tells a tab about overlays). A failed refresh is retried by the next check, and the first check reads once more so changes made since the first snapshot are not missed. A failed check keeps the data and says why.
- **Known limitations:** An empty event log at the first check is not watched until it has an entry. Not run in a real window.
