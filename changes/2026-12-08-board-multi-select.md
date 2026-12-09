---
category: Added
changelog: Mill Board web UI can select several cards and move, park, tag or close them in one confirmed action.
---
## 2026-12-08 - Mill Board: multi-select card actions

- **Added:** a Select mode on the board. Tap cards (or "Select all" in a column), pick move, park, tag or close, review the list, then apply. Each card goes through its own per-card op, so its rules, claims and history apply as usual; a refused card is reported and the rest still go through. Works by touch at 390 px. Card #1755.
- **Known limitations:** no bulk assign yet; the loop runs in the page, so closing the tab midway leaves the rest unchanged.
