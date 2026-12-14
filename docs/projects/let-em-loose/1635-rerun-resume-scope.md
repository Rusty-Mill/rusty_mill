# Agent block re-run: what "resume" needs (card #1635, Q140)

Status: **scoping note, nothing built** (Nano, 2026-12-14, D1105 card: provider session id design after the launcher kill). Child of `1635-agent-block-rerun-design.md` §5.

## Where it stands

- D332: the re-run key asks resume or clean each time; resume is offered only when a provider session id was captured.
- D690 (TUI) and the GUI confirm (#2261) ask **yes/no for a clean paid run** only. `terminal.rerun` carries no `resume`, which means clean (Q140's default).
- `rusty_orch builder` sessions (`builder_session`) store no provider session id. The id machinery that exists lives in the BBP moderator: `rusty_bbp_host` derives a Claude id from `(master, task, role)` and captures a Codex `thread_id` into a `.provider` file (`432-codex-session-resume-design.md`). A builder launch uses neither path, so a builder run cannot be resumed today.

## What a real resume needs, in order

1. **Capture.** Per provider: Claude accepts a caller-chosen `--session-id`, so the builder launcher can derive one from `(claim, n)` with no new capture; Codex picks its own, so the launcher must read `thread_id` from its first turn's `thread.started` event. Either way the id is stored per `(claim, n)`.
2. **Store.** A new sidecar table beside `builder_session` (own v1 tag; `builder_session` layout is positional bincode and stays untouched, as D404 and D1105). A schema change, so it needs Nano's go.
3. **Re-run command.** `builder rerun --resume` reads the previous session's id, refuses when none is stored or the provider's rollout is gone, and passes it to the launcher. Credentials are still revoked and re-minted (design §1, Tokens): a resumed conversation never keeps old tokens.
4. **Wire.** `RerunRequested` gains `resume: bool` (additive field; new mux wire bit, flag on its PR).
5. **Prompt.** The TUI and GUI offer resume only for an agent block whose session has a stored id; otherwise they keep today's clean-only line, naming the reason.

## Decisions for Nano before any of it is built

- Go for the sidecar table (step 2) and the wire field (step 4).
- Whether Codex resume is in scope, or Claude only first (Claude needs no capture, so it is the smaller slice).

Recommendation: Claude-only first, steps 1 to 5 as three small PRs, Codex after.
