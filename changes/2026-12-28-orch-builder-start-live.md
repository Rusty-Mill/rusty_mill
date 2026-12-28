---
category: Added
changelog: Mill Board gets an exclusive conditional take and undo (card_take if_rev, card_untake); rusty_orch builder start --live uses them (#1892).
---
## 2026-12-28 - orch builder start, live path (card #1892, slice 3)

- **Added (Mill Board):** `card_take` with `if_rev` (plus `id`, `project`, optional `require_tags` / `forbid_tags`) takes exactly one card exclusively. One write checks the revision, project, tags, dependencies and the project's state, and refuses a card anyone holds, including the caller. The returned `rev` is the acquisition identity. `card_untake` (`id`, `if_rev`) reverses that one move: only the claim holder, only while no write has touched the card since, back into the queue it was entered from. `card_take` without `if_rev` is unchanged (it still resumes the caller's own claim).
- **Added (orch):** `rusty_orch builder start ... --live` (and `RUSTY_ORCH_LIVE_START=1`; the default is the dry run) takes the card exactly as read, opens BBP task `card-N`, posts one `claim` and runs `builder run`. A failure that proves nothing began (the take's refusal, `bbp open` failing before a task existed) returns the card to Ready at the acquisition revision. An unknown take, an existing task, an ambiguous `bbp open`, a failed claim post or a failed `builder run` leave the card claimed with a note and undo nothing.
- **Known limitations:** never run against a live board or bbp; the board side is tested on a real `Board`, the orch side through fakes and pure checks of the take and undo replies. `builder run` makes real model calls, so a live start needs Nano's go on Hive. The `card_approve` check (Q2) is still open; the tag alone counts as the go.
