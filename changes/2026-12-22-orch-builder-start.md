---
category: Added
changelog: rusty_orch builder start --card N --dry-run prints the BBP task and claim plan for an approved Ready card (#1892).
---
## 2026-12-22 - orch builder start, dry run (card #1892, slice 2)

- **Added:** `rusty_orch builder start --card N --board URL --project P --dry-run` reads the card, re-checks it is startable (Ready, unclaimed, `design-approved`, no hold tag, dependencies Done) and prints the plan as one JSON line: task `card-N`, the brief made from the card's text and the claim text. It writes nothing.
- **Known limitations:** without `--dry-run` it fails closed. Opening the task, claiming the card on the board and the paid builder run are later slices and need Nano's go. Restart safety rests on `bbp open` refusing an existing `card-N` task.
- **Changed (board watcher):** `Summary` now carries the card's id, project, revision and dependency ids, and the board reader is strict: a missing or mistyped field, malformed tags, a missing `claim`, an unreadable project status or a dependency reply for another card is an error, never a default. `board_list` asks for `view: "full"` so listed cards carry those fields; this is not yet checked against a live board. `builder start` binds its plan to the same id, revision and dependency set across three reads.
