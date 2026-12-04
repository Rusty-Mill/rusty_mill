---
category: Added
changelog: `rusty-mux-ctl archive-export ID` prints an archived agent run as remind-me capture arguments (card #1570).
---
## 2026-12-04 - Export an archived run to remind-me

- **Added:** `rusty-mux-ctl archive-export ID` (card #1570, rusty_term D452, Nano's choice 2026-12-04) reads the record through `archive-show` and prints one JSON line shaped as `remind_me_auto_capture` arguments: `title`, `summary` (card, program, exit, label, who and why, archive time as a UTC date), `conversation` (the transcript), `tags` (`rusty_mux`, `agent-run`, `card-…`, `label-…`) and `metadata` (every header field, `occurred_at`). An agent posts it; the mux writes nothing outside and gains no dependency. No wire change.
- **Security:** a record marked `sensitive: yes` exports its header lines only, never its transcript (D339).
- **Known limitations:** a transcript over 500,000 bytes keeps its end and says so (`transcript_cut`); one record per call; the good/bad label sidecar is not read yet (its slice comes next).
