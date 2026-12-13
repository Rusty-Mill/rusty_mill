---
category: Added
changelog: The Portfolio tab groups what Portfolio Intelligence reports into dormancy, activity, duplicate, consolidation and name-match lists, each saying what it does not claim.
---
## 2026-12-11 - Wheelhouse: Portfolio tab lists by kind

- **Added:** findings show under a heading per kind, in a fixed order (dormancy, activity, duplicate candidates, consolidation candidates, name matches); empty kinds are left out. Dormancy reads "observed inactivity for a window, not abandonment"; duplicate and consolidation lists say the owner decides (card #1707, slice 4a).
- **Known limitations:** no per-project detail yet and no dormancy chip on the tab (both need a selection key and a per-tab chip, slice 4b). Activity and dormancy appear only when `sync_config` and `derived` are set.
