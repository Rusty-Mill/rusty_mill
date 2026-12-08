---
category: Added
changelog: `rusty_orch builder rerun` starts a fresh builder session on a claim that already ran one.
---
## 2026-12-08 - `rusty_orch builder rerun` (card #1635)

- **Added:** `rusty_orch builder rerun` takes `builder run`'s flags and runs through the same atomic admission, budget check and launch fence, as a new session number; it refuses a claim with no earlier session. The old run's token is already revoked when its process ends, so no two are live. Per Nano's choice of 2026-12-08 (D~lel:1635:rerun-owner-process), re-run starts from the card and no long-lived orch process owns ended blocks; the design note and decisions record it.
- **Known limitations:** it starts clean: no provider session id is captured, so resume (D332) is not offered. Nothing calls it yet: the mux's `RerunRequested` relay needs a configured supervisor hook that runs it, and the client's resume-or-clean prompt is not built.
