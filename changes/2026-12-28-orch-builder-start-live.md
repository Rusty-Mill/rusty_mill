---
category: Added
changelog: rusty_orch builder start takes the card, opens its BBP task, posts the claim and hands it to builder run (#1892).
---
## 2026-12-28 - orch builder start, live path (card #1892, slice 3)

- **Added:** `rusty_orch builder start <config> --card N --board URL --project P --roster R --profiles F <builder run flags>` (no `--dry-run`) claims the card on the board with `card_take` (atomic, Ready to Building), opens BBP task `card-N` with the card's text as the brief, posts one `claim` and runs `builder run` on it. A failure after the card is taken is noted on the card and the card released. `bbp open` refusing an existing `card-N` task makes a second start fail closed.
- **Known limitations:** never run against a live board or bbp: the board and bbp steps are unit-tested through fakes and the claim request and reply parsing are tested on fixtures. `builder run` makes real model calls, so a live start needs Nano's go on Hive. No execution link is written (that is for goal runs). The `card_approve` check (Q2) is still open; the tag alone counts as the go.
