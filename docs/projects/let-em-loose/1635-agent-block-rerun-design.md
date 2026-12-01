# Agent block re-run: design (card #1635)

Let Em Loose, 2026-11-30. Status: **draft**; resume-or-clean decided by Nano 2026-11-30 (§5). Child of card #1569.

## 0. What it builds on

- **rusty_term handoff D338** (`docs/projects/rusty_term/handoff/DECISIONS.md`, Nano 2026-11-18; its held-block wording narrowed by D366 and D375, the agent-block rule stands): agent blocks re-run through the orchestrator and the profile, never by replaying argv, because their tokens are scoped and short-lived. A held non-agent block already re-runs in place (`terminal.rerun`, PR #1846; TUI key #1919; GUI key #1944). Restore runs nothing (rusty_term handoff D72).
- **Launch profiles** (`1571-launch-profiles-design.md`, D160-D162): orch resolves the profile, mints credentials, launches through a `rusty-mux-ctl own` child, revokes at end. The mux grants at launch, each service revokes, orch holds both keys.
- **Orch is the only executor** (`mux-hosted-agents-design.md` §2-§3): the mux never starts or stops an agent on its own.
- **Today** the mux server refuses `terminal.rerun` for a block launched with its own environment, descriptors or owner (`rerun` in `rusty_mux_server/src/state.rs`).

## 1. Decisions to log as `[default]` (reversible)

| Point | Default | Why |
|---|---|---|
| Initiator | The mux server relays the re-run request to orch; orch does the work as the block's owner through `rusty-mux-ctl own`. The mux never calls a service itself. | rusty_term handoff D338 and orch-only execution; a client holding orch's keys would break "orch holds both keys". |
| Same block or new | A **new** block in the same window; the old held block stays, labelled. The new `Launch` carries `agent`, `role`, `card` (rusty_term handoff D336). | The old block holds the archive and evidence (#1570); C46 ownership is per launch. |
| Reuse | `resolve(agent, project, lens, card)` and preflight unchanged; the card's worktree or a fresh one; the profile decides isolation. | One launch path, no second one to keep safe. |
| Tokens | Revoke the old run's credentials first, then mint new ones: never both live. New records, not renewed ones. | No overlap window for a stolen token. |
| Admission | A builder re-run goes through the **same atomic admission** as a first launch: `orch_lens::builder::admit` under the store lock held across loading sessions, admission and saving the new row (`rusty_orch/src/builder/live.rs`). It refuses a claim whose latest session is live or whose candidate is stored with tests pending or passed, and enforces the per-claim and board-wide limits. Completed rows are kept; the re-run takes a **new session number** before any credential is minted. Order is fixed (§2): checks that need no state first, then reservation, then mint and launch; a failure after reservation releases the slot and saves the row `failed` at once. | Retrying an archived block, or two overlapping requests, must not launch duplicate builders. |
| Claims, lease | A new orch run under the same claim and epoch, with a fresh lease and slot; the old lease is released first. It spends budget like any rerun: an agent-requested one after the budget is spent is refused, a human one becomes an inbox escalation (D33). | Keeps D33 and the claim log whole. |
| Until built | Reword the mux refusal to: "re-run: agent blocks are re-run by the orchestrator through the agent's profile, which is not built yet; start the run again from its card". | Tells the user what to do now. |

## 2. Flow

1. User presses the re-run key on an ended agent block; the client sends `terminal.rerun`.
2. The client asks resume or clean (§5), then the mux server, seeing an agent block (`agent` set), sends orch a re-run request naming block, card, role and the choice instead of refusing.
3. **Before reservation**, orch does every check that needs no persisted state change, outside the admission guard's write: the human's choice and paid-run confirmation (§5, §3) are in the request; the claim is eligible; the budget allows it (D33; an agent-requested re-run over budget is refused, a human one becomes an inbox escalation); the old run is over; the profile resolves and preflight passes. A failure here returns the reason and writes nothing.
4. **Reservation** is the atomic admission above (`orch_lens::builder::admit`, one store lock across load, admit and save). It re-checks live sessions, stored candidates and limits, because the earlier checks are advisory, and persists the new session row as `admitted` with a new session number. Completed rows are not touched.
5. **After reservation**, orch revokes the old run's credentials, mints the new ones, and launches through `rusty-mux-ctl own`. Any failure here (mint, launch, a lost mux) revokes whatever was minted, frees the slot and claim hold, and saves the row as `failed` (a terminal status) in the same bounded step, under a brief store lock; it never leaves an `admitted` row with no launch. A crash between reservation and launch is **not** covered by anything built: `orch_lens::builder::recover` is a pure function with no caller outside tests, and recovery is left to #1320 (D189: crashed rows keep counting against admission limits until then). So reconciliation is an **implementation prerequisite** of this feature (§6 step 0), not an assumption.
6. The new block appears beside the old one; the client's reply says which. The reason of any refusal or failure is shown in the client.

## 3. Cost and trust

A re-run key starts a paid model run from one keypress. Paid calls are on Nano's ask-first list, so the key is shown only to a lease holder, the client names the agent and card in its confirmation line, and a human re-run that would exceed budget becomes an inbox item, not a launch.

## 4. Not in this note

No change to restore (rusty_term handoff D72), no store or schema change, no argv replay, no new executor in the mux.

## 5. Resume or clean (Nano, 2026-11-30)

Nano chose **ask on each re-run** on the decision card "Should re-running an ended agent block resume its saved conversation or start clean?" (thread decision `cmsg_017MoLbtrGAAcyE1PVPZXuN65s8Jux7FWET9JyXH8zrw8S`, option C), recorded as D~lel:1635:rerun-ask-resume-or-clean.

So the key prompts every time: **resume** (offered only when a provider session id was captured, as in `432-codex-session-resume-design.md` and `600-builder-session-design.md`) or **clean** (profile only). With no captured id the prompt offers clean alone, with the reason. The choice is one more field on the re-run request to orch (`resume: bool`), not a stored setting.

## 6. Build order once approved

0. **Reconciler** (prerequisite, shared with #1320 so there is one): per row, under the store lock and compare-and-set on the row's phase and generation, end as `aborted` an `admitted` row that has no mux block bound and is past its `launch_by` deadline (reservation time plus the launch wall and grace, stored in the row). A held BBP slot does **not** exempt it: the row records the slot it took, and the reconciler releases that slot (closing orch's duplicated descriptor and ending the cgroup hold, which also frees the slot lock the hold's own exit would not), frees the claim hold, and revokes any credential recorded for the row. It never touches a row with a bound block or a row younger than `launch_by`. A `running` row is touched only by the unbound-open rule below. Run on orch start and on a timer.
   **Unbound open.** The `admitted` to `running` authorization is persisted before the mux block is opened, and the two are separate calls, so a crash between them leaves a `running` row with no block. To resolve it without launching twice, the row records `open_by` (authorization time plus the open wall and grace), and `own.launch` carries the row's `(session, generation)` as an idempotency key that the mux stamps on the block it creates. A `running` row with no bound block and past `open_by` is resolved by the reconciler: it asks the mux for a block with that key; if one exists it **adopts** it (binds it to the row, no second launch); if the mux answers that none exists, it ends the row `aborted` by the same compare-and-set, bumps the generation, revokes the credentials and releases the slot and claim hold; if the mux cannot be reached the row is left as it is and retried, never guessed. A launcher that resumes first looks the key up before opening, and one that resumes after an abort finds its generation stale. Rows with a bound block, and genuinely running turns, are untouched.
0b. **Launch fence** (prerequisite; today `rusty_orch/src/builder/live.rs::save` replaces a row without checking its previous phase and `orch-bbp` `builder::run` proceeds through prepare, hold and open without re-reading admission): each reservation carries a `generation` and a `launch_by` deadline in its row. Every launch step that acquires something (BBP slot hold, credential mint, block open) and every row save is a compare-and-set on `(session, generation, expected phase)` under the store lock. The `launch_by` check applies **only to pre-launch transitions**: each acquiring step and the step that authorizes opening the block (the `admitted` to `running` transition) reject once now is past `launch_by`. Once that transition has been accepted, later saves (the end of the turn, cleanup, submission, the terminal row) keep the generation and phase checks but have no deadline, so a launch that legitimately runs past `launch_by` can still record its terminal outcome and never stays `running` for want of a save. A step rejected by the deadline performs bounded cleanup itself (release the slot it holds, revoke what it minted), saves `failed` if the row is still its own, and exits. The reconciler's abort bumps the generation, so a launcher that resumes after being aborted finds its generation stale; one that resumes after `launch_by` but before the reconciler ran is stopped by the deadline check, so an expired reservation never launches a paid run in either order. The final step, opening the mux block, is the point of no return and carries the same compare-and-set.
1. Mux: relay request to orch and the reworded refusal (small, cloud-buildable).
2. Orch: the re-run command over the existing launch path, with revoke-then-mint and budget check.
3. Client prompt (resume or clean) and the line naming the agent and card.
