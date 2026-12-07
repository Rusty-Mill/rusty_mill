---
category: Added
changelog: Wheelhouse gains the read-only view model for its Mill Board tab (slice S1, card #1706); no UI yet.
---
## 2026-12-07 - Wheelhouse Mill Board tab, slice S1

- **Added:** `wheelhouse::board`, a closed enum of the board's read operations and parsers for their replies (projects, columns, card pages, milestone progress, change check), and `Board::run_read`, which runs them through the existing board client. Pure and tested; nothing is drawn or polled yet.
- **Known limitations:** The tab itself (S2 onward) and the 20 s poll (S4) are not built; the shared board client still lives under `lel`.
