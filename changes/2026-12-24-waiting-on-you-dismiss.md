---
category: Added
changelog: Wheelhouse "waiting on you" tab: A on a Choose row opens a confirm, then moves the card to Done and adds a "dismissed" note (card #1871, slice 3).
---
## 2026-12-24 - Dismiss a "waiting on you" Choose card

- **Added:** `lel/dismiss.rs`, the Dismiss flow of the "waiting on you" tab (D1261). A on a Choose row checks the credential (`board_whoami`: it must be able to move and comment), re-reads the card (it must be open and must not carry `needs-hands-on`), shows a confirm with the exact card and revision, and sends nothing until Dismiss is pressed. Then `card_move` to Done fenced on that revision and, only if the board accepted it, one `card_comment`. A refusal, a stale revision or an unknown outcome is shown in words and never retried; a failed note after the move says the card is Done. The pane reads again after a move. Enter does nothing.
- **Changed:** the tab says what happened last under the list.
