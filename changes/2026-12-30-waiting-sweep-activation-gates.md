---
category: Added
changelog: Offline activation gates for the waiting-on-you sweep planner (card #1870 slice 2b); not activated.
---
## 2026-12-30 - Waiting sweep: activation gates

- **Added:** three gates the owner required before the routine runs. A human-created card with an empty body no longer suppresses all filing (an unknown creator still fails closed). The lock card is named by id and checked for project and the `sweep-lock` tag, never found by title; a live run without a verified lock plans no file or close. Every close carries the card revision it was planned at, and a card with no known revision is not closed; the routine closes with `card_move` and `if_rev` (`card_close` has no `if_rev`), then comments the reason. 7 new tests.
- **Known limitations:** nothing is activated: no routine, no Board write. Whether the credential's role may `card_move` an owned card to Done is unproven until the dry run reads it.
