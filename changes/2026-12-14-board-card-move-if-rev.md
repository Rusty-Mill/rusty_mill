---
category: Added
changelog: Mill Board `card_move` takes an optional `if_rev` that refuses a move on a card changed since it was read.
---
## 2026-12-14 - Mill Board `card_move` `if_rev` fence

- **Added:** `card_move` accepts an optional `if_rev` (the card `rev` the caller saw). The check runs inside the same write as the move; on a mismatch the board refuses with a `StaleRev` error (HTTP 409) and writes nothing. Absent `if_rev` behaves as before. Needed by Wheelhouse Move (card #1808, D1122).
- **Known limitations:** only `card_move` is fenced; other ops are unchanged.
