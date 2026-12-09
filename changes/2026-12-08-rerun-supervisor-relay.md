---
category: Added
changelog: A re-run of an agent's block with no owner to ask goes to a same-account supervisor connection.
---
## 2026-12-08 - Mux: re-run requests reach a supervisor (card #1635, D641)

- **Added:** `Features::RERUN_SUPERVISOR` (second word, bit 4). With `RERUN_REQUESTS`, a connection of the server's own account that negotiates it is told `RerunRequested` for an agent's block that has no owner that can be asked (lowest client id; an owner that negotiated `RERUN_REQUESTS` is still asked first). `RerunRequested` carries the agent's `card` (field 74, optional), also to owners; `rusty-mux-ctl own` ignores it.
- **Known limitations:** nothing connects as a supervisor yet: `rusty-mux-ctl supervise` is the next slice, so the refusal pointing to the card still shows. Wire change: flagged for review.
