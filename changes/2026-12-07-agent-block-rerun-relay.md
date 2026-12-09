---
category: Added
changelog: Re-running an ended agent block in the mux is passed to its owner (the orchestrator) instead of refused.
---
## 2026-12-07 - Agent block re-run: mux relay to the owner (card #1635, D640)

- **Added:** `terminal.rerun` on an agent's block is sent to its owner as `RerunRequested` (`Features::RERUN_REQUESTS`, second word bit 3; server message 0x94; field 84 `resume`). `rusty-mux-ctl own` prints a `rerun-requested` line. A block with no listening owner is refused with a pointer to its card.
- **Known limitations:** the orchestrator does not yet act on it (revoke, mint, admit, launch a new block) and the clients' resume-or-clean prompt is not built, so nothing starts a new run yet. Plain held blocks re-run as before.
