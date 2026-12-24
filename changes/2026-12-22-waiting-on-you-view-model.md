---
category: Added
changelog: Wheelhouse "Waiting on you" view model (pure): Decisions, Choose and Do groups, oldest first, with empty-group notes (card #1871, slice 1).
---
## 2026-12-22 - "Waiting on you" view model

- **Added:** `lel/waiting.rs` in Wheelhouse, the pure view model of the pane beside the LEL inbox: a `board_list` parser, the three groups oldest first, an empty note per group, selection that survives a refresh, and the chip text. Dismiss is allowed on Choose rows only.
- **Known limitations:** not hosted in the window yet (slice 2) and Dismiss is not built (slice 3). The step line is the card's `state`; falling back to its latest question comment needs a `card_get` and comes with slice 2.
