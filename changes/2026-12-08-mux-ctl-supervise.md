---
category: Added
changelog: `rusty-mux-ctl supervise COMMAND` runs a command for each re-run request of an agent's block with no owner.
---
## 2026-12-08 - `rusty-mux-ctl supervise` (card #1635, D641)

- **Added:** `rusty-mux-ctl supervise COMMAND [ARG]...` connects as the re-run supervisor (`RERUN_REQUESTS` + `RERUN_SUPERVISOR`) and starts COMMAND for each request, with `RUSTY_MUX_BLOCK`, `RUSTY_MUX_CARD`, `RUSTY_MUX_RESUME` and who asked (`RUSTY_MUX_PRINCIPAL`, the account's stable id, and `RUSTY_MUX_CLIENT`) in its environment. It checks none of them; the orchestrator decides (D400). It does not wait for the run (an agent session is long): a thread reaps it, and stdout gets one JSON line each for `rerun-started`, `rerun-failed` and `rerun-finished` (exit `status`). COMMAND's stdout goes to stderr and its stdin is empty, so stdout holds only those lines. A request for a block whose run has not ended starts nothing and prints `rerun-skipped`. It holds no keys and starts no agent itself; COMMAND is the user's script around `rusty_orch builder rerun`, which maps the card to its `--claim`. It exits `Unreachable` when the connection ends, to be restarted by whatever runs it. Needs the server's own account.
- **Known limitations:** stacked on #2235 (the feature bit). COMMAND inherits this process's environment. The client resume-or-clean prompt (Q140) is still unbuilt, so requests carry `resume=false`.
