# Decisions: let-em-loose

The decision log is remind-me, project `let-em-loose` (AGENTS.md "Decisions and questions"). [../DECISIONS.md](../DECISIONS.md) is its generated export and is never hand-edited (Mill Board #1712; D1273, D1274). The hand-written log, D1–D404 with every section's full text, is frozen in [../DECISIONS-legacy.md](../DECISIONS-legacy.md). Legacy numbers keep their meaning (`let-em-loose D43`); D1001 up are global. How to record a decision: [SPEC.md](SPEC.md) § Recording decisions and questions.

## Tags

The legacy entries were tagged as follows (the legend from the hand-written log). **Agreed** records the original author's report of Nano's approval; it is not independent verification or an operational authorization. **Proposed** means it is the working direction but still awaits a design or confirmation. From D46 on, entries carry a project-handoff tag instead: `[stated]` or `[agreed]` (Nano's, with an attributable reference; ask before changing) or `[default]` (an agent's choice; revise with a new entry saying why), plus the remind-me id and a key.

Tag mapping for rows written before this pack:
- **Agreed** (D1–D45, except D14) = `[agreed]`: the author's report of Nano's approval. Treat it as Nano's; don't change it without asking him.
- **Proposed** (D14) = `[open]`.

Provenance: "Agreed" rows are author-reported approvals. Their evidence is Nano's answers in Mill Board card comments and remind-me decision memories, so cite one of those alongside the D# when you can. [§ Authority, provenance and current contracts](#authority-provenance-and-current-contracts) below states this too. Merging docs authorizes nothing: implementation starts, live or paid model calls, spending and deployment each still need Nano's go on the card.

Legacy rows from D46 on carry a v1.2 tag (`[stated]`, `[agreed]`, `[default]`) and a `remind-me:` line with the memory id, or `pending` when remind-me wasn't connected; from D52 on they also carry a stable `Key.` (`lel:<card>:<slug>`). The tag, rejected options and source of every row are in the log; the export shows the number, date, decision and why. New decisions are logged by the `let-em-loose-expert` subagent; see [.claude/agents/let-em-loose-expert.md](../../../../.claude/agents/let-em-loose-expert.md).

## Authority, provenance and current contracts

The original author reported the design approvals below in [#1384](https://github.com/Rusty-Mill/rusty_mill/pull/1384). The external [source concept](https://claude.ai/artifact/JoCPd4weXwkJ7Zy8qMjiJJ) and Mill Board card numbers are provenance pointers, not independently verified approval records in this bundle. Where no attributable approval is linked, the reported approval remains subject to owner verification. In particular, D41–D45 originated as the author's report of #704 approval. The later D42 expiry and D44 zero-floor choices are explicitly recorded by the coordinator in [the owner-decision record](https://github.com/Rusty-Mill/rusty_mill/pull/1384#issuecomment-6614620497), including its source/confirmation reference.

Repository rules in [AGENTS.md](../../../../AGENTS.md) and [CONTRIBUTING.md](../../../../CONTRIBUTING.md) govern contributions. Merged BBP and orch contracts govern their implemented behavior; this concept bundle and the mutable external doc cannot supersede them. Later decisions supersede earlier concept text only within that authority boundary. This documentation correction authorizes no implementation starts, live provider calls, spending, credentials, deployment or settings changes. Separately approved implementation work retains its own authorization and review gates.

Precise contracts used by this guide:

- [BBP claims addendum](../../../../crates/libs/protocol/rusty_bbp/docs/spec/bbp-claims-addendum.md): C-R4 and **Runs and candidates** for authenticated executable evidence; **Reads, delta and subscriptions** for tool-read visibility; **Failing runs block**, C-R8 and **Action marks** for human overrides and fenced state changes; **Budget** for claim allowances. These are merged contracts, rather than new permission from this guide.
- [Provider IDs, ADR-0019](../../../../crates/apps/rusty_orch/docs/adr/0019-provider-ids.md): save-time conversion and rollback limits.
- [Lens core, ADR-0021](../../../../crates/apps/rusty_orch/docs/adr/0021-lens-runner-core.md) and [operator assertions](../../../../crates/apps/rusty_orch/crates/rusty_orch/src/lens/assertions.rs): zero-rate v0 admission and operator-controlled no-overage/host-clearance checks.
- [Inbox action planning](../../../../crates/apps/rusty_mill_board/src/inbox.rs) (`plan`, `plan_task`, `Total::extend`) and [BBP CLI adapter](../../../../crates/apps/rusty_mill_board/src/bbp_cli.rs): revision-fenced previews/actions, per-reason behavior and whole-task totals.

## #1449 corrections

Corrected by [#1449](https://github.com/Rusty-Mill/rusty_mill/pull/1449) (merged 2026-11-04, 515bfb3f). These rows were disputed on #1384; the log now carries the corrected text, and [§ Authority, provenance and current contracts](#authority-provenance-and-current-contracts) links the merged contracts behind them. Where a row and a merged contract still differ, the contract wins.
- D34: stored provider names convert at save time per ADR-0019; old binaries can't read new snapshots, so rollback means not resuming them.
- D37: golden-set SIGNOFF is human digest-attestation checked by the host. CODEOWNERS and file presence don't prove who wrote it.
- D42: at report-only expiry without approved limits, new affected tasks pause; open tasks keep their settings and frozen digests.
- D43: a budget Approve only extends the allowance and reopens or resumes, and the failure block stays. Only an explicit, revision-fenced human `accept` or `choose` (addendum C-R8) bypasses it.
- D44: a cleanup passes when both deltas are ≤ 0 and at least one is < 0, and is skipped with the reason recorded when both baseline metrics are 0. The D42/D44 choices are Nano's, recorded in [#1384 comment 6614620497](https://github.com/Rusty-Mill/rusty_mill/pull/1384#issuecomment-6614620497).
- QUESTIONS Q13, Q14, Q23 (and Q19, Q28, Q30) were rewritten to point at the merged addendum and inbox contracts.
