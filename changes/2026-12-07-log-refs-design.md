---
category: Added
changelog: Mill Board cards can point at decisions and questions in remind-me's global log by number (card #1711).
---
## 2026-12-07 - Mill Board log refs

- **Added:** `card_update log_refs` (`D1004`, `Q1007`, `rusty_term D44`; at most 8). The card stores only the pointer. `card_get` returns `log`: the current text, status (live, superseded, open, answered) and link from remind-me, or `unknown` / `unreachable`, never dropped. Cards carry `log_blocked` (an open blocking question, from a 60 s cache, never a live call) wherever they are returned: `card_get`, a write's reply, and `board_list` in the full and summary views, paged or not; summaries also carry `log_refs`. The card dialog shows the entries.
- **Added:** `--remind-me-url` (`MILL_BOARD_REMIND_ME_URL`) and `REMIND_ME_TOKEN` (read-only); https, or http only when the host is exactly a loopback name or address (parsed, not prefix-matched, so `127.0.0.1.evil.example` gets no token); redirects are not followed. Without them every ref shows `unreachable`.
- **Known limitations:** the REST query is built from remind-me's stored row shape and is not yet checked against a live instance; `card_add` takes no `log_refs`; the old `decision` and `question` comment kinds are unchanged.
