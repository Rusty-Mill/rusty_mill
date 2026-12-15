---
category: Added
changelog: Wheelhouse gains the Mill Board write path (W1): a closed Write enum, its client call, outcome parsing, whoami read-only mode and drift tests; no UI yet.
---
## 2026-12-14 - Wheelhouse write path W1 (card #1809)

- **Added:** `Write` (`card_comment`, `card_move`, `card_approve`), run through the same board client as reads (`Board::run_write`), with `Settled` outcomes: the board's refusal text unchanged, and a stale digest or an unknown outcome (timeout, lost pipe) leads to one `card_get` and never a second write. `Access` reads `board_whoami` to hide keys the credential lacks. Tests G1 to G6, including a schema drift test against `rusty_mill_board::api::ops()`.
- **Known limitations:** no UI and no caller yet (W2 to W4, #1810 to #1812). `Move` has no `if_rev` fence until the board adds one (#1808).
