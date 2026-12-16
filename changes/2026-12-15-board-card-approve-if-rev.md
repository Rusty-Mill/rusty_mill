---
category: Added
changelog: card_approve takes an optional if_rev: the approval is refused, with nothing written, if the card changed since the readback.
---
## 2026-12-15 - card_approve `if_rev` fence (card #1812)

- **Added:** optional `if_rev` on `card_approve` (`Board::approve_fenced`), checked in the same write as the approval, like `card_move`'s. The text digest does not cover the card's column, so a card moved away, or to another column with a gate to the same destination, could have its different transition approved from the old readback; now that is a `StaleRev` refusal. Wheelhouse always sends the readback's `rev`. Callers that omit it behave as before.
- **Tests:** a card moved to Blocked after the Backlog readback is refused with nothing written (rev, card and events unchanged) and accepted at the fresh rev; an unfenced call is unchanged; the API arguments.
