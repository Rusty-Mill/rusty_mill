---
category: Added
changelog: The Wheelhouse Mill Board tab opens a card's detail with Enter.
---
## 2026-12-13 - Wheelhouse Mill Board tab, slice S5

- **Added:** Enter on a card opens its detail (column, project, claim, state, summary, acceptance, tags and the recent comments, with how many older ones are not shown), read through the board client with `card_get` and `history: "recent"`. Left or Enter goes back; a new project closes it. A refresh, including one the poll starts, reads the open card again too. Read-only. A failed read stays on the list and says why.
- **Known limitations:** Each fact and comment is one line, cut to the width; no wrapping or scrolling yet. Not run in a real window.
