---
category: Fixed
changelog: Wheelhouse "waiting on you" Dismiss now addresses the card by its immutable id and refuses any answer that is not that card (card #1871).
---
## 2026-12-24 - Dismiss is bound to the selected card

- **Fixed:** `lel/dismiss.rs` sent `card_get`, `card_move` and `card_comment` to `#number` and accepted any usable `card_get` reply. They now go to the card's UUID from the selected row. The reply must be that card (same `id` and `number`), read by the same strict reader as the list (`card_of`: UUID `id`, numeric `number`, all-string `tags`, string `column`), with a non-empty column that is not Done, a title and `rev`, no claim, `needs-nano` and not `needs-hands-on`. The note is added only when the move receipt shows that card in Done; any other receipt says so, adds no note and reads the pane again.
