# Agent block re-run: what "resume" needs (card #1635)

Status: **scoping note, nothing built and nothing authorized.** It does not approve resume, a provider, a schema change or a wire change; each needs its own owner decision. Child of `1635-agent-block-rerun-design.md` §5 (the resume-or-clean decision lives there, not here).

## What exists today

- **Wire:** `RerunRequested.resume: bool` and the optional `resume` argument of `terminal.rerun` are already in the mux protocol and relayed by the server (`rusty_mux` proto `message.rs`, server `state.rs::rerun`). The TUI and GUI re-run keys omit it, so they run clean only (rusty_term D690, rusty_term Q140).
- **Builder session identity:** a builder run is launched through `claude-agent-acp` (`orch-bbp/src/acp.rs::run`), which gets a `sessionId` from `session/new` per run. That id is the transient ACP session, not a stored provider conversation. `builder_session` and its sidecars store no provider session id.
- **Conversation state:** the run's private Claude config dir is a `SessionDir` that is removed when the run ends (`rusty_orch/src/builder/live.rs`, `Drop`), so nothing a provider could resume survives the run today.
- The BBP moderator has its own id machinery (`432-codex-session-resume-design.md`); a builder launch uses none of it.

## What a real resume would need

1. **Investigate** whether `claude-agent-acp` supports loading or resuming a prior session, and what state that needs retained after the run. Until this is answered, no capture design is sound; deriving a CLI session id is not sufficient on its own.
2. **Retain** the conversation state across the run's end (change to the `SessionDir` lifetime), with a retention and cleanup rule.
3. **Capture and store** the resumable identity per `(claim, n)`, in a new sidecar table with its own v1 tag (`builder_session` stays untouched, as let-em-loose D404 and D1105).
4. **Re-run command:** `builder rerun --resume` reads it, refuses when none is stored or the state is gone, and still revokes and re-mints credentials.
5. **Clients:** offer resume only when a stored identity exists; otherwise keep the clean-only prompt and say why. The wire field needs no change.

## Owner decisions needed first

Whether to investigate step 1 at all, then whether to retain state (step 2) and add the table (step 3). Recommendation: do step 1 as a read-only spike before any design.
