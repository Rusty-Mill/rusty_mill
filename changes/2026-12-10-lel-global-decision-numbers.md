---
category: Changed
changelog: Let Em Loose decisions take their number from remind-me's global log from D1001 up; lel_decisions.py ignores those numbers (#1723).
---
## 2026-12-10 - Let Em Loose decisions use the global numbers

- **Changed:** `let-em-loose-expert` logs each decision and question to remind-me first (`decision_ref` / `question_ref` `"next"`) and writes the returned D1001+ number into `LEL/DECISIONS.md` as an index row and pointer section (no copied decision text), instead of a `D~<key>` that `lel_decisions.py stamp` numbers at merge. `stamp` refuses to allocate past D1000. The script ignores numbers above 1000 in its numbering, stale-stamp check, key check and unstamp, so D1 to D1000 stay `stamp`'s range, D1001 and up are global, and the two sequences cannot collide. Tests cover both.
- **Known limitations:** a legacy `D~<key>` already pending in a PR is still stamped. The other five expert prompts landed in #2204.
