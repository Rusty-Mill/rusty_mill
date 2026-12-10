# Let Em Loose: decisions

Each entry gives the decision, why it was made, and what was rejected. **Agreed** records the original author's report of Nano's approval; it is not independent verification or an operational authorization. **Proposed** means it is the working direction but still awaits a design or confirmation. From D46 on, entries carry a project-handoff tag instead ([handoff/DECISIONS.md](handoff/DECISIONS.md)): `[stated]` or `[agreed]` (Nano's, with an attributable reference; ask before changing) or `[default]` (an agent's choice; revise with a new entry saying why), plus the remind-me id and a key. Only the `let-em-loose-expert` subagent appends entries; recording is best effort and duplicates are reconciled by key. A PR names its new entries `D~<key>` (the key below) in the index row, the heading and every reference, never a number; `python3 .github/scripts/lel_decisions.py stamp` swaps in the next free D-numbers just before the PR is queued, and CI rejects duplicate ids, orphan `D~lel:…` references and, in the merge queue, any still-pending id. Reference scope: every `.md` under this folder; `D~<key>` placeholders in syntax examples are not references. Allocation is serialized by review: stamp only after merging fresh `main`, queue one number-allocating PR at a time, and verify the pushed stamped head with `check --final --base origin/main` (two stamps against the same base pick the same number). If `stamp` is interrupted, rerun it against the same base or run `unstamp`; it refuses to start over from a changed base. If a stamped PR loses its number to `main`, run `unstamp` before merging `main`, then merge, then `stamp`; CI also rejects a number whose `**Key.**` differs from the one on `main`. Dates are when the decision was made. Where an earlier entry and a later one conflict, the later one wins. The detailed BBP rules are in the claims addendum, `crates/libs/protocol/rusty_bbp/docs/spec/bbp-claims-addendum.md` (PR #1386).

## Authority, provenance and current contracts

The original author reported the design approvals below in [#1384](https://github.com/Rusty-Mill/rusty_mill/pull/1384). The external [source concept](https://claude.ai/artifact/JoCPd4weXwkJ7Zy8qMjiJJ) and Mill Board card numbers are provenance pointers, not independently verified approval records in this bundle. Where no attributable approval is linked, the reported approval remains subject to owner verification. In particular, D41–D45 originated as the author's report of #704 approval. The later D42 expiry and D44 zero-floor choices are explicitly recorded by the coordinator in [the owner-decision record](https://github.com/Rusty-Mill/rusty_mill/pull/1384#issuecomment-6614620497), including its source/confirmation reference.

Repository rules in [AGENTS.md](../../../AGENTS.md) and [CONTRIBUTING.md](../../../CONTRIBUTING.md) govern contributions. Merged BBP and orch contracts govern their implemented behavior; this concept bundle and the mutable external doc cannot supersede them. Later decisions supersede earlier concept text only within that authority boundary. This documentation correction authorizes no implementation starts, live provider calls, spending, credentials, deployment or settings changes. Separately approved implementation work retains its own authorization and review gates.

Precise contracts used by this guide:

- [BBP claims addendum](../../../crates/libs/protocol/rusty_bbp/docs/spec/bbp-claims-addendum.md): C-R4 and **Runs and candidates** for authenticated executable evidence; **Reads, delta and subscriptions** for tool-read visibility; **Failing runs block**, C-R8 and **Action marks** for human overrides and fenced state changes; **Budget** for claim allowances. These are merged contracts, rather than new permission from this guide.
- [Provider IDs, ADR-0019](../../../crates/apps/rusty_orch/docs/adr/0019-provider-ids.md): save-time conversion and rollback limits.
- [Lens core, ADR-0021](../../../crates/apps/rusty_orch/docs/adr/0021-lens-runner-core.md) and [operator assertions](../../../crates/apps/rusty_orch/crates/rusty_orch/src/lens/assertions.rs): zero-rate v0 admission and operator-controlled no-overage/host-clearance checks.
- [Inbox action planning](../../../crates/apps/rusty_mill_board/src/inbox.rs) (`plan`, `plan_task`, `Total::extend`) and [BBP CLI adapter](../../../crates/apps/rusty_mill_board/src/bbp_cli.rs): revision-fenced previews/actions, per-reason behavior and whole-task totals.

| # | Decision | Status |
| --- | --- | --- |
| D1 | Lenses, not stages | Agreed 2026-11-01 |
| D2 | Converge on claims, not conversation | Agreed 2026-11-01 |
| D3 | The board computes confidence | Agreed 2026-11-01 |
| D4 | Budget is the price of certainty | Agreed 2026-11-01 |
| D5 | Nano writes intent and judges exceptions | Agreed 2026-11-01 |
| D6 | Keep dissent honest | Agreed 2026-11-01 |
| D7 | Several blind candidates, including a rebel | Agreed 2026-11-02 |
| D8 | The board is the context | Agreed 2026-11-02 |
| D9 | Planning, building and testing are concurrent | Agreed 2026-11-02 |
| D10 | Research: learn, don't inherit | Agreed 2026-11-01 |
| D11 | BBP is a pure protocol | Agreed 2026-10-11, reaffirmed 2026-11-02 |
| D12 | orch is model-independent, via ports and adapters | Agreed 2026-11-02; providers refined in D34 |
| D13 | No agent-to-agent calls | Agreed 2026-11-02 |
| D14 | Tool-using agents join through the board over MCP | Proposed 2026-11-02; decided 2026-11-04, after v0 (D60) |
| D15 | Concurrent, event-driven evidence posting | Agreed 2026-11-02 |
| D16 | Value-driven scheduling is a shadow experiment | Agreed 2026-11-02 |
| D17 | Build in the rusty_mill monorepo | Agreed 2026-11-02 |
| D18 | The dedup experiment gets a fresh repo and intent only | Agreed 2026-11-01 |
| D19 | The Factory repo holds process and config only | Agreed 2026-11-02 |
| D20 | No fourth executor: extend orch (reopened by D103, re-closed by D104) | Agreed 2026-11-02; reopened 2026-11-04 (D103); re-closed 2026-11-05 (D104) |
| D21 | Thin slice first, then let it build itself | Agreed 2026-11-01 |
| D22 | Ground truth sits outside the agents' loop | Agreed 2026-11-02; designed in D37 |
| D23 | Defer existing code and the smaller gaps | Agreed 2026-11-02 |
| D24 | Audit remind-me before building | Agreed 2026-11-01 |
| D25 | Design first on every card | Agreed 2026-11-02 |
| D26 | The name is Let Em Loose | Agreed 2026-11-02 |
| D27 | Claims sit beside the stage lifecycle | Agreed 2026-11-02 (#593) |
| D28 | Replay determinism, not order independence | Agreed 2026-11-02 (#593) |
| D29 | Scoring and budget defaults | Agreed 2026-11-02 (#593) |
| D30 | A failing test blocks acceptance | Agreed 2026-11-02 (#593) |
| D31 | Superseding a claim | Agreed 2026-11-02 (#593) |
| D32 | When a dependency collapses | Agreed 2026-11-02 (#593) |
| D33 | Action marks and held reruns | Agreed 2026-11-02 (#593) |
| D34 | Lenses, providers and local models | Agreed 2026-11-02 (#594) |
| D35 | The inbox is a read view over BBP in Mill Board | Agreed 2026-11-02 (#595) |
| D36 | Value scheduling lives in orch, with a pre-registered rule | Agreed 2026-11-02 (#596) |
| D37 | Holdouts, protected tests, golden sets, calibration | Agreed 2026-11-02 (#597) |
| D38 | Phase B intents and spend | Agreed 2026-11-02 (#596) |
| D39 | remind-me gets an explicit project parameter | Agreed 2026-11-02 (#592) |
| D40 | Build the slice before designing more | Agreed 2026-11-02 |
| D41 | Gate on code erosion, not only behaviour | Agreed 2026-11-03 (#704) |
| D42 | Erosion limits come from our own history | Agreed 2026-11-03 (#704) |
| D43 | No erosion-specific override; budget approval is separate | Agreed 2026-11-03 (#704) |
| D44 | Scheduled cleanups pay erosion down | Agreed 2026-11-03 (#704) |
| D45 | Rust only; unmeasured code is reported, not failed | Agreed 2026-11-03 (#704) |
| D46 | Three-tier escalation for design questions | [stated] 2026-11-03 (handoff) |
| D47 | Ask the project expert before Nano | [stated] 2026-11-03 (handoff) |
| D48 | Never invent a decision; unsourced goes to OPEN_QUESTIONS | [stated] 2026-11-03 (handoff) |
| D49 | The handoff pack is scoped to the project folder | [default] 2026-11-03 (handoff) |
| D50 | One decision log, D-numbering continues | [default] 2026-11-03 (handoff) |
| D51 | The expert is the single writer of settled answers | [default] 2026-11-03 (handoff) |
| D52 | rusty_erosion location and core/adapter module split | [default] 2026-11-03 (#704) |
| D53 | One host: everything deploys on BaileyAi | [stated] 2026-11-03 (#598, #599, #594) |
| D54 | Lens shell reaches BBP through one `bbp mcp` session per lens | [default] 2026-11-04 (#594) |
| D55 | Orch-originated intents are parked | [stated] 2026-11-03 (general) |
| D56 | Windows-specific #600 behaviour is tested by a Windows shadow run and golden cases | [stated] 2026-11-03 (#600) |
| D57 | #596 adds an erosion pass rule: no worse than baseline on 4 of 5 runs | [stated] 2026-11-04 (#596) |
| D58 | #599 §6 schema and API changes approved | [stated] 2026-11-04 (#599) |
| D59 | #598 §6: task_paused, intent_revised and data classes approved | [stated] 2026-11-04 (#598) |
| D60 | Tool-using agents join over MCP after v0 ships | [stated] 2026-11-04 (general) |
| D61 | #708 alien review lens parked until v0 runs (superseded by D74) | [stated] 2026-11-04 (#708) |
| D62 | The rest of #598 §6 approved | [stated] 2026-11-04 (#598) |
| D63 | #600's Windows GUI is judged only on Windows | [stated] 2026-11-04 (#600) |
| D64 | #600 builders are Claude CLI only in v0 | [stated] 2026-11-04 (#600) |
| D65 | A Windows result that contradicts a Linux pass reaches the claim by Nano's reopen | [stated] 2026-11-04 (#600) |
| D66 | The #600 builder-session design is approved (launch path reopened by D103, re-closed by D104) | [stated] 2026-11-04 (#600); reopened 2026-11-04 (D103); re-closed 2026-11-05 (D104) |
| D67 | #722 drops the claim/evidence hash DAG; a linear per-line chain only | [stated] 2026-11-04 (#722) |
| D68 | #722: a broken chain fails every load | [stated] 2026-11-04 (#722) |
| D69 | #722: chained line framing, no BBP schema bump | [stated] 2026-11-04 (#722) |
| D70 | #722 adds `bbp verify` | [stated] 2026-11-04 (#722) |
| D74 | #708 alien review lens unparked (supersedes D61) | [stated] 2026-11-04 (#708) |
| D75 | #708 alien review lens design v1 approved (shadow-only) | [stated] 2026-11-04 (#708) |
| D76 | `lens run` merges as a disabled slice until the accept-line source lands | [stated] 2026-11-04 (#594) |
| D77 | `claim_card` carries each claim's accept line and each evidence item's note and strength | [stated] 2026-11-04 (#594) |
| D78 | #708 alien hunt runs as a runner pass, outside the scheduler | [default] 2026-11-04 (#708) |
| D79 | #599 watcher posts as a `watcher` roster role | [default] 2026-11-04 (#599) |
| D80 | #599 maintenance tasks are opened by the human and named in `factory/apps/<app>.json` | [default] 2026-11-04 (#599) |
| D81 | #599 lesson trigger 2 detects reverts from the action mark and git | [default] 2026-11-04 (#599) |
| D82 | #704 slice 2: erosion profile recognition, invocation, opt-out, base, measured set and modes | [default] 2026-11-04 (#704) |
| D83 | #599 watcher dedups by finding key and slot in `watch_finding` | [default] 2026-11-04 (#599) |
| D86 | #598 build defaults while 598-gaps-design.md is unavailable | [default] 2026-11-04 (#598) |
| D88 | #704 D42 expiry pause: go-live, count, what pauses, opt-out | [default] 2026-11-05 (#704) |
| D91 | #704 slice 3: erosion escalation detail in the inbox | [default] 2026-11-05 (#704) |
| D92 | #599 track records: job rows, pivotal scope, ground truth, weight, PR split | [default] 2026-11-05 (#599) |
| D93 | #599 track records score pivotal reviews against ground truth only | [stated] 2026-11-04 (#599) |
| D94 | Let Em Loose designs live in the repo, in their first draft PR | [stated] 2026-11-04 (general) |
| D96 | #708 orch runs the alien lens's probes itself, sandboxed | [stated] 2026-11-05 (#708) |
| D97 | #708 slice 4d: probe scratch trees and cargo time limit | [default] 2026-11-05 (#708) |
| D98 | #708 alien hunt reads the candidate and its diffs through `get_artifact` | [default] 2026-11-05 (#708) |
| D99 | #708 slice 4c: `lens run --alien`, its config entry and its trigger | [default] 2026-11-05 (#708) |
| D100 | Design mux-hosted agent ptys (D20 and D66's launch path reopened for that design) (superseded by D103) | [stated] 2026-11-04 (mux, #600) |
| D101 | Tools go through the gateway, and the agent process is jailed | [stated] 2026-11-04 (#726) |
| D102 | orch and the gateway stay separate | [stated] 2026-11-04 (#726) |
| D103 | Agents get mux-hosted ptys (supersedes D100; reopens D20 and D66) | [stated] 2026-11-04 (mux, #600, #726) |
| D104 | The mux-hosted agent ptys design is approved (re-closes D20 and D66) | [stated] 2026-11-05 (mux, #600, #726, #732) |
| D105 | Takeover events go under claims log schema 5, with no schema 6 bump | [default] 2026-11-05 (mux, #732) |
| D106 | `human_touched` is derived in the fold, not stored | [default] 2026-11-05 (mux, #732) |
| D107 | `lel-jail` v0 launch contract: `orch-jail` crate, `jail.json` fields, setup order, tests | [default] 2026-11-05 (#600, #732) |
| D108 | #600 cgroup holder, slot hand-off and cgroup `quiesce` | [default] 2026-11-05 (#600, #732) |
| D109 | Takeover end drains delivered input through `takeover_closing` (amends D104 item 2) | [stated] 2026-11-05 (mux, #732, PR #1502) |
| D110 | #704 slices 4–5: cleanup trigger and calibration build defaults | [default] 2026-11-05 (#704) |
| D111 | #599 `rusty_orch lens record`: read-only calibration report command | [stated] 2026-11-05 (#599) |
| D112 | #599 `claim_history` gains `min_authors`, golden results, evidence refs, reopen wakes and candidate provenance | [stated] 2026-11-05 (#599) |
| D113 | #704 slice 4: cleanup mode, consolidate inputs, split | [default] 2026-11-05 (#704) |
| D114 | #704 D44 cleanup half-limit leg: repo head vs last cleanup | [stated] 2026-11-06 (#704) |
| D115 | #704 approved erosion limits: a human-only host record | [stated] 2026-11-06 (#704) |
| D116 | A GUI shows the LEL stage strip as a derived read-only display and the product intent as a read-only brief | [stated] 2026-11-04 (general) |
| D117 | #704 `rusty_orch consolidate`: public subcommand approved as built in PR #1539 | [stated] 2026-11-06 (#704) |
| D118 | #704 D115/D114 build: the limits record, its command, the open check and orch's half-limit leg | [default] 2026-11-06 (#704) |
| D119 | #704 `bbp erosion approve` and `bbp erosion limits`: both commands and their trust model approved as built in PR #1543 | [stated] 2026-11-06 (#704) |
| D120 | #704 slice 4d: half-limit leg firing rule, measuring, `--bbp-bin` and pending base | [default] 2026-11-06 (#704) |
| D121 | #704 slice 4d: `rusty_orch consolidate` half-limit leg changes approved as built in PR #1544 | [stated] 2026-11-06 (#704) |
| D122 | Mill Board `external_refs`: observation-only references for non-Orch execution, approved in principle | [stated] 2026-11-10 (general, #1432) |
| D123 | #1432 S5 design defaults: ADR location, providers, capability, summary flags, card_take | [default] 2026-11-11 (#1432) |
| D124 | #1432 S5 external refs design (ADR-0006) approved as written for implementation | [stated] 2026-11-11 (#1432) |
| D125 | #1432 S5 clarifications: `unknown` refs not evictable, S5a document readback, refs on the domain `Card` | [default] 2026-11-12 (#1432) |
| D126 | #1432 S5: card summaries drop `has_execution` and `has_external_refs` (supersedes D123 item 4) | [stated] 2026-11-12 (#1432) |
| D127 | Design freeze: no new Let Em Loose design until its first run | [stated] 2026-11-12 (general) |
| D128 | M1 committed: #758 items 1-3, #1123, #1124, #1166 to Ready; #1092 waits for the BaileyAi host; #754 out | [stated] 2026-11-12 (general, M1) |
| D129 | Lost designs not needed for M1; #1402 builder-session rebuild waits until after the first run | [stated] 2026-11-12 (general, M1) |
| D130 | M1 design steps approved as one batch of runbooks and config (changes D25 for M1) | [stated] 2026-11-12 (general, M1) |
| D131 | Deploy on BaileyAi authorised for M1 (protocol host, orch, Mill Board inbox); BaileyAi confirmed as host; #1092 released | [stated] 2026-11-13 (general, M1) |
| D132 | #1092: Mill Board runs as its own user (`mill-board`) on BaileyAi, reaching `bbp` through a narrow sudo rule | [stated] 2026-11-16 (1092, M1) |
| D133 | Lens, domain and skill packs load lazily; a role is defined by its lens; the project expert becomes a domain knowledge pack (direction; design is post-first-run) | [stated] 2026-11-16 (general, #723) |
| D134 | #1124: no paid runs for now; the first smoke run is local-only and no spend ceiling is authorised | [stated] 2026-11-16 (1124, 1166) |
| D135 | #1123: Factory gets a top-level `lenses/` and `lens.json` | [stated] 2026-11-16 (1123) |
| D136 | #1123: the operator lens loads no knowledge file in v0; its prompt stays flat (D34) | [stated] 2026-11-16 (1123) |
| D137 | `rusty_orch lens breaker` is a read-only report with no reset | [default] 2026-11-17 (#758) |
| D138 | orch maps `sensitive_paths` to launcher `hide` via agents.json, and `real_data` to `bbp dry-run` | [default] 2026-11-17 (#758) |
| D139 | A lens post with no taint entry reads as `sensitive` (unknown ids from lost posts) | [default] 2026-11-17 (#758) |
| D140 | One paid lens run approved for 2026-11-17 (`--max-passes 5`, default call cap); supersedes D134 for that run only | [stated] 2026-11-17 (1124) |
| D141 | Run 1 toy `sweep` smoke run stays local-only; run 2 SSH host launcher brief is paid (codex now, claude after its `no_overage` entry) | [stated] 2026-11-17 (1124, 1166) |
| D142 | #1092: `/srv/lel` paths stay `container_file_t` on BaileyAi; no relabel before run 1 | [default] 2026-11-17 (1092) |
| D143 | D127's "first run" is a clean #1166 pass (settled claim, inbox fires, `bbp verify` clean); the freeze holds until a rerun meets it | [stated] 2026-11-17 (general, 1166) |
| D144 | #1166: rejecting `executed` from lens replies at `post::parse` is a bug fix, not new design | [default] 2026-11-17 (1166) |
| D145 | #1166: the llama.cpp 500 on valid harmony output is a host/adapter issue, not design | [default] 2026-11-17 (1166) |
| D146 | #1166: an inbox-exercising seed is a test-fixture choice; thresholds and escalation rules unchanged | [default] 2026-11-17 (1166) |
| D147 | #1166: the llama.cpp rebuild and the Qwen reasoning budget are held until the rerun's per-pass log shows which slot failed (D145 fix held, not applied) | [stated] 2026-11-17 (1166) |
| D148 | #1166 smoke-2: candidates never reviewed (stale question view) is an orch bug fix, re-read the question with `claim_card` | [default] 2026-11-17 (1166) |
| D149 | #1166 smoke-2: the architect prompt must say a claim has no `evidence` field (use `refs`); a prompt bug fix | [default] 2026-11-17 (1166) |
| D150 | #1166 smoke-3: the architect prompt also says one claim post per reply, no evidence post; a prompt bug fix | [default] 2026-11-17 (1166) |
| D151 | #1166: the first-run bar is met through reviewer prompt wording (support only when the brief supports the claim); Q54 resolved for now | [stated] 2026-11-17 (1166) |
| D152 | #1166: no host change; rerun smoke-4 after the prompt fixes alone (D147 hold stays) | [stated] 2026-11-17 (1166) |
| D153 | #1166: the Qwen reasoning budget (`--reasoning-budget 2048`) is the one host change allowed before smoke-5; the llama.cpp rebuild stays held | [stated] 2026-11-17 (1166) |
| D154 | #1166 smoke-4: Nano drops claim 6 (grounded score 0, deviates from the brief); Q has no accepted or chosen candidate | [stated] 2026-11-18 (1166) |
| D155 | Standing rule: every run's read-back includes the grounding audit before Nano acts on an escalated claim | [stated] 2026-11-18 (1166) |
| D156 | #1166 smoke-5: the architect prompt must say every claim sets `answers` to the question's id; a prompt bug fix | [default] 2026-11-18 (1166) |
| D157 | #1166: keep the D143 bar (criterion 3 not reworded); build D156 and rerun as smoke-6; the all-dropped BBP rule returns to Nano only if candidates keep dropping | [stated] 2026-11-18 (1166) |
| D158 | The grounding audit (D155) also covers candidates the board dropped, as a read-only report | [stated] 2026-11-18 (1166) |
| D159 | D143 criterion 3 for an audit-rescued candidate: one reopen, a lens run, then Nano's `choose` counts (D158 stays) | [stated] 2026-11-18 (1166) |
| D160 | #1571: Nano approves the agent launch profiles design as written (composition, env delivery, no service credentials in the jail, hooks deferred, build order) | [stated] 2026-11-18 (1571) |
| D161 | #1571 v0 isolation is `same_user` (agents run as Nano's user); `agent_user` once the BaileyAi host writes are approved | [stated] 2026-11-18 (1571) |
| D162 | #1571 profile files live in Factory (`factory/agent-profiles/*.json`, `factory/project-profiles/*.json`) | [stated] 2026-11-18 (1571) |
| D163 | #1166: reword the A2 fixture as "Proposed action, not run" (seed claim A stays the control); does not close Q53 | [stated] 2026-11-18 (1166) |
| D164 | Smoke-7 is the first run under D143; the D127 design freeze lifts; builder sessions (#1402, #600) are released first | [stated] 2026-11-18 (1166, general) |
| D165 | #600 builders: the Claude CLI in the v0 jail uses Nano's subscription (Q15) | [stated] 2026-11-19 (1318) |
| D166 | #600 v0: the Claude CLI reads Nano's `~/.claude` login through a read-only jail root (written exception to D101, `same_user` v0, expires with the gateway #726) | [stated] 2026-11-19 (1318, 600) |
| D167 | One paid run approved: the #1318 toy-claim acceptance run (2 builders, 45 min, one claim) after the Claude `no_overage` assertion is added; #1320 not approved | [stated] 2026-11-19 (1318) |
| D168 | #703: new bbp CLI surface `bbp human --decision ID` and `bbp decision` approved | [stated] 2026-11-24 (703) |
| D169 | #703: board-side API changes in PR #1844 (Escalations::act decision id, Escalations::applied, inbox_act `settled`) approved as built | [stated] 2026-11-24 (703) |
| D170 | #703: an uncertain inbox send is written ahead as a pending mark on the Remediate card; closed as not applied only on proof (SUPERSEDED by D171) | [stated] 2026-11-24 (703) |
| D171 | #703: Mill Board never closes a Remediate card from BBP's log; it only notes once the decision id shows applied (with rev); supersedes D170 | [stated] 2026-11-24 (703) |
| D172 | #703: PR #1844 surface approved as built, including required `--fence` on `bbp human --decision` (closes Q63) | [stated] 2026-11-24 (703) |
| D173 | #1416: the LEL tab in rusty_term reads BBP through the Mill Board HTTP API (inbox via `inbox_list`/`inbox_act`; new read endpoints for claims, intent and spend) | [stated] 2026-11-24 (1416) |
| D174 | #1416: the LEL tab view model and parsing live in rusty_term, fixtures from `bbp inbox --json` plus a drift test; no shared crate | [default] 2026-11-24 (1416) |
| D175 | #1092: the inbox runs on a second Mill Board on BaileyAi with its own SQLite file; rusty_tick retired, live board untouched | [stated] 2026-11-25 (1092) |
| D176 | #430: rusty_bbp's co-edit fold moves onto rusty_crdt's Rga as a pure swap; admission (overlap/stale refusal) unchanged, golden logs byte-identical | [stated] 2026-11-25 (430) |
| D180 | #726/#1407 umbrella sandbox and gateway design approved; satisfies D25 for #1375–#1382 and #1412 (not #723); approves no §11 ask-first item | [stated] 2026-11-25 (726, 1407) |
| D181 | #726 tool authority (O1 a): reviewed Factory policy PRs grant in-scope tools, Nano's inbox approve per token for widening, no model in the grant path | [stated] 2026-11-25 (726, 1407) |
| D182 | #726 sccache (O2 a): jailed builders write per session only; orch's trusted build of `main` refills the shared cache; rewords D101 | [stated] 2026-11-25 (726, 1380) |
| D183 | #726 witness output posts as non-scoring messages; only a witness/ACP mismatch posts as `cited` `counter` evidence; no BBP schema change (O3) | [default] 2026-11-25 (726, 1412) |
| D184 | #726 remind-me through the gateway is read-only for jailed agents; writes fail closed until rusty-remind-me takes a trusted identity (O4) | [default] 2026-11-25 (726, 1376) |
| D179 | #1234: the dedup-manager experiment repo setup is approved | [stated] 2026-11-25 (1234, 600) |
| D177 | #1404 build defaults from the recovered #600 design: builders_per_claim 1, max_live_builders 3; budget admission as approved; `builder_session` fields | [default] 2026-11-25 (1404) |
| D178 | #1405: Windows-only intent lines are recognised by a frozen-input mapping file keyed by line; the check is orch's, no BBP change | [default] 2026-11-25 (1405) |
| D190 | #447 step 6: no claims-mode `bbp human` verb needs a signed receipt for now; claims-mode verbs unchanged | [stated] 2026-11-25 (447) |
| D191 | #447 step 6: BBP human-gate schema/API items approved as a set (`task_opened.gates`, `bbp open --gates scratch`, `bbp human --approval`, `--op by:` refusal) | [stated] 2026-11-25 (447) |
| D192 | #447 step 6: a receipted answer's op is `by:<approver>/rcpt:<sha>`; `--approval` excludes `--op` and `--decision` | [default] 2026-11-25 (447) |
| D193 | #447 step 6: only `approve-plan`/`approve-merge` need a receipt on an owned task; other verbs keep today's labels | [default] 2026-11-25 (447) |
| D194 | #447 step 6: board approval public key committed at `crates/apps/rusty_bbp_host/keys/board-approval.ed25519.pub`, compiled in | [default] 2026-11-25 (447) |
| D195 | #447 step 6: the scratch-repo list is a host file in the BBP directory, changed by a bbp operator command that records each approval | [stated] 2026-11-25 (447) |
| D187 | #1318 v0 builder launch defaults: ACP permission allow_once + logged; usage 0 when unreported; `tail -F acp.log` viewer; mirror from frozen inputs; no jail token before #1382 | [default] 2026-11-25 (1318) |
| D188 | #1318 slice design approved; a builder's candidate reaches BBP only on `end_turn` with the `.lel/submit` marker and a non-empty diff, else the session ends Failed | [stated] 2026-11-25 (1318, 600) |
| D189 | #1318 S5 `builder run` defaults: explicit launcher flags, holder deadline past orch's grace, `sh` fd-4 wrapper, no recover in `builder run`, built-in prompt, `claude-builder` seat and op ids, store opened per step | [default] 2026-11-25 (1318) |
| D196 | #724: the redrawn `factory-map.svg` is accepted as the Factory map for now | [stated] 2026-11-25 (724) |
| D197 | #1318 D167 toy-run runbook: BaileyAi as baileyrd from merged main, own BBP dir in ~, fresh toy repo, two concurrent `builder run`s, fail-closed checks, run record by PR | [default] 2026-11-25 (1318) |
| D198 | #1416 slice 2: claim field bindings, stage strip derivation rule, brief text as a plain input | [default] 2026-11-25 (#1416) |
| D199 | #1318: read-only `rusty_orch builder sessions` command for the toy-run verdict is approved | [stated] 2026-11-26 (1318) |
| D201 | #705: SlopCodeBench spike design approved; Phase A starts now, options O1–O3 a, pre-registered rules; Phase B spend not approved | [stated] 2026-11-26 (705) |
| D202 | #705: `tree-sitter-python` 0.25 added to `rusty_erosion` (new `Cargo.lock` entry) | [stated] 2026-11-26 (705) |
| D203 | #432 Codex session capture: provider-blind log scan, refuse the resume turn when no id was captured | [default] 2026-11-26 (432) |
| D204 | #432 design and `BBP_PROVIDER_SESSION` approved; build waits until #600 lands | [stated] 2026-11-26 (432) |
| D208 | #705: Phase B paid run approved, 11 checkpoints, factory vs bare Claude CLI control, D44 cleanups off, $170 shadow ceiling, after #1320; supersedes D134 and D201's "not approved" for this run only | [stated] 2026-11-26 (705, 1320) |
| D211 | #432: S1 may open as a draft PR before the S0 live Codex check; it leaves draft only with S0's result | [default] 2026-11-27 (432) |
| D185 | #723: Nano confirms "Work cards ... 723" means start the #723 design now (supersedes D164's hold for #723 only); build waits for design approval | [stated] 2026-11-25 (723) |
| D186 | #723: the composition's project layer is DOMAIN.md + the Ai Env Manager manifest, not `.factory/overlay.md` | [stated] 2026-11-17, recorded 2026-11-25 (723) |
| D205 | #723: the lens composition design (PR #1871, `723-lens-composition-design.md`) is approved as written; build may start | [stated] 2026-11-26 (723) |
| D206 | #723 / Q48: one role set for orch; the lens is the role, Factory role files give only ground rules, Factory's gated pipeline stays outside orch | [stated] 2026-11-26 (723) |
| D207 | #723 / Q46: knowledge and standards stay in Factory `knowledge/` and `standards/`, read through a catalog adapter | [stated] 2026-11-26 (723) |
| D209 | #1382: the token mint lives in a new sans-IO crate `orch-token`; orch-bbp writes the token file and `jail.json` slot | [default] 2026-11-27 (1382) |
| D212 | #1382: code waits for the gateway cards #1375-#1379; only the slice plan merges now | [stated] 2026-11-27 (1382) |
| D213 | #1551: the D132 guard admits `verify` beside `inbox` and `human`, same `--dir` rules | [default] 2026-11-27 (1551) |
| D214 | #1551: the anchor timer `MILL_BOARD_BBP_ANCHOR_SECS` is off unless set; BaileyAi sets 900 only after design approval and host authorisation | [default] 2026-11-27 (1551) |
| D215 | #1551: the claim-log anchor lives on the BaileyAi inbox board only; an off-machine copy waits for outside agents | [stated] 2026-11-27 (1551) |
| D216 | #1414: `rusty_orch lens why` output joins `bbp why --claim` steps to lens_record jobs; model and cost not reported yet (Q67) | [default] 2026-11-27 (1414) |
| D217 | #1415: `bbp canary` prints a profile report on a resolved ref; orch `Canary` adapter keys failures `canary:<sha>:<profile>`; $0, runs under any `watch_usd` | [default] 2026-11-27 (1415) |
| D218 | bbp_factory Backlog cards released to be worked; supersedes D164's "later" and D201's "D164 stands" | [stated] 2026-11-27 (general, 1414, 1415) |
| D219 | #1414: additive `project` and `memory_type` on remind-me's POST /api/memories approved; built on a rusty-remind-me card; lessons wait for it | [stated] 2026-11-27 (1414) |
| D220 | #1416: the LEL tab reads claims through a new read-only `bbp claims` verb and Mill Board `lel_claims`/`lel_spend` | [stated] 2026-11-27 (1416) |
| D221 | #1416: `bbp claims` prints a plain array of claim views; brief text is not served yet | [default] 2026-11-27 (1416) |
| D222 | #1416 slice 4: Approve, Reject and Choose are a pure view model over `inbox_act`; the claims, intent and spend endpoints are a separate PR | [default] 2026-11-27 (1416) |
| D223 | #1375-#1378: the gateway's §11 public API and config items approved as a set (session binding, `identity`, `mode`/`connections`, `session_ended`, `per_session` default, `lelPolicy`) | [stated] 2026-11-27 (1375, 1376, 1377, 1378) |
| D224 | #1551: the claim-log anchor design (PR #1931) is approved; board-side code may start; the BaileyAi host change still waits | [stated] 2026-11-27 (1551) |
| D225 | #1379: the sandbox fs/shell server is the crate `crates/apps/rusty_orch/crates/orch-fs-shell` (package and binary `orch-fs-shell`) | [default] 2026-11-27 (1379) |
| D226 | #1379: the gateway launches each per_session stdio child from a new per-target setting that templates its command, args and env from verified token claims | [stated] 2026-11-27 (1379, 1377) |
| D227 | #1379: orch-fs-shell confines nothing; critic mode withholds only `write`; claiming confinement needs evidence from the jail; no gateway launch in PR #1951 | review constraint (dottiusmaximus), not an owner decision, 2026-11-28 (1379) |
| D230 | #1381: gateway skill source implementation defaults (startup snapshot, pack digest, file cap, strict `[skills]`, `skills.rs` core) | [default] 2026-11-28 (1381) |
| D232 | #1382 slice 2: the token is written in rusty_orch's builder launch (`builder/live.rs`), not orch-bbp; token file, claim and logging defaults | [default] 2026-11-28 (1382) |
| D233 | #1382 slice 2: `builder run` gains `--token-key`, `--token-kid`, `--lens-policy`, optional and all-or-nothing; none keeps token-less launches | [stated] 2026-11-28 (1382) |
| D240 | #1319: the synthetic-tree generator is the rusty_mill crate `crates/tools/lel_treegen`; its answer manifest stays outside the tree and every sandbox | [default] 2026-11-28 (1319) |
| D241 | #1319: perf measurement protocol (cold/warm, median of 5, crash injection at 10/50/90%, crash loss in minutes, scaled delta) | [default] 2026-11-28 (1319) |
| D242 | #1319: same-pixels fixtures are codec-free PNG/JPEG byte assemblies; the generator is independent of the #1238 golden set | [default] 2026-11-28 (1319) |
| D243 | #1319: the real-drive stats pass prints aggregates only; sample hashing is opt-in and only counts leave the machine | [default] 2026-11-28 (1319) |
| D246 | #1319: BaileyAi and its data disk are the reference for the dedup speed targets; `perf` runs a 1/10 slice, calibrated by one full 500 GB run | [stated] 2026-11-28 (1319) |
| D249 | #1382 slice 3: early revocation approved, fail closed: gateway `lelPolicy.revoked` and a `rusty_mcp_server` call to end a revoked token's sessions | [stated] 2026-11-28 (1382) |
| D250 | #1382 slice 3: revocation implementation defaults (`revoked.jsonl` format, 401/503 split, 1 s poll thread, `HttpHandler::revoke` ends the revoked credential's sessions only, orch appends at every session end) | [default] 2026-11-28 (1382) |
| D251 | #1318: jailed Claude builders get writable CLI state from a per-session `CLAUDE_CONFIG_DIR` in the run dir, with only `.credentials.json` linked read-only; amends how D166 delivers the login | [stated] 2026-11-28 (1318, 600) |
| D270 | #1381: the gateway finds the skill catalog through an optional `factory` key inside `lelPolicy`; absent, no skills are served | [stated] 2026-11-28 (1381) |
| D271 | #1381: a gateway skill pack is a Factory `domains.json` token; its files are the knowledge and standards files the map lists; URI `skill://<token>/<path>` | [stated] 2026-11-29 (1381) |
| D252 | #1642: claude.ai, voice and rusty_term reach the inbox through the existing BaileyAi inbox board, exposed over HTTPS with OAuth as a second connector; the exposure still needs host authorisation | [stated] 2026-11-28 (1642) |
| D253 | #1642: the end-to-end run is a separate $0 run that seeds an escalation in `/srv/lel/bbp` with `1166-seed-inbox.sh`, approved by Nano from claude.ai; #1318 and the D132 guard unchanged | [stated] 2026-11-28 (1642, 1646) |
| D254 | #1642: the end-to-end wiring design note (PR #1964, head 11790e85e) is approved; satisfies D25; the BaileyAi exposure still waits (D252) | [stated] 2026-11-29 (1642) |
| D268 | #1642: the D252 exposure is authorised as Tailscale Funnel on BaileyAi (loopback board; only `/mcp`, `/health` and OAuth routes published) plus the `claims` guard; `verify` (D213) and the anchor timer (D214) not covered | [stated] 2026-11-29 (1642) |
| D269 | #1646: `1646-e2e-run.sh` calls `1166-seed-inbox.sh` unchanged and sources `1092-board-lib.sh` with its own task `lel-1646-e2e` and marker; `--check` is a read-only read-back that does not check the approver or client | [default] 2026-11-29 (1646) |
| D272 | #1642: the inbox connector signs in as a named agent `lel-inbox` (role human, holds admin) minted over loopback; first-admin.token stays bootstrap-only; #1646 requires `MB_TOKEN` | [default] 2026-11-29 (1642, 1645, 1646) |
| D255 | #1380 layered workspace step design approved as written (D25); code after #1318's toy run; §8 ask-first items still need their own yes | [stated] 2026-11-29 (1380) |
| D256 | #1380 B2: jailed builders get a reflink-seeded `target/` per session from orch's build of `main`, not sccache; amends D182's mechanism and D101's sccache clause | [stated] 2026-11-28 (1380, 726) |
| D257 | #1380: the typed workspace layout is a module `orch_bbp::workspace`, not a new crate | [default] 2026-11-28 (1380) |
| D258 | #1380: session admission refuses under a free-space floor; provisional default 40 GiB until BaileyAi's /srv is measured (field is ask-first) | [default] 2026-11-28 (1380) |
| D259 | #1380: `workspace gc` removes a view when no live session names it and it is older than 24 h | [default] 2026-11-28 (1380) |
| D260 | #1380: a critic's cwd is a per-session scratch write root; the view stays a read root; no JailSpec change | [default] 2026-11-28 (1380) |
| D261 | #1236: the holdout leak review is by a local non-builder model other than the author; no Claude session reads holdout test bodies | [default] 2026-11-28 (1236) |
| D262 | #1236: the stage-1 holdout suite is frozen at `bbp open`, staged at `/srv/lel/dedup-manager-holdout/`, digest proven by a scratch-dir dry open | [default] 2026-11-28 (1236) |
| D263 | #1236: the stage-1 dedup app is Rust stable, pinned; one toolchain in the mirror and holdout profile | [stated] 2026-11-28 (1236) |
| D264 | #1236: the stage-1 holdout suite is written by local gpt-oss-120b, Qwen3.6 fallback; the other model does the D261 leak review | [stated] 2026-11-28 (1236) |
| D265 | #1236: tests reach the dedup app through a CLI line added in a new stage-1 intent version, which replaces v0.1-stage1 (supersedes D179's INTENT.md contents) | [stated] 2026-11-29 (1236) |
| D266 | #1236: the new INTENT.md lands by re-creating dedup-manager with one commit holding only it; the v0.1-stage1 commit is deleted | [stated] 2026-11-29 (1236) |
| D267 | #1236: the seam revision of the dedup intent is labelled 0.1.1-stage1; v0.2 stays reserved for the deferred scope | [stated] 2026-11-29 (1236) |
| D273 | #1236: Nano approved the intent 0.1.1-stage1 text (sha256 `20928a70…`) and the #1236 holdout suite design | [stated] 2026-11-29 (1236) |
| D274 | #1318: a jailed builder's memory cap is the cgroup's `memory.max`, not RLIMIT_AS; RLIMIT_AS becomes a 1 TiB backstop | [default] 2026-11-30 (1318) |
| D318 | #1318: a builder jail also reads the directory of `/etc/resolv.conf`'s target when it lies outside the read roots; lel-jail lets that one self-derived, read-only directory be owned by a system account; the free handshake checks DNS in the jail | [default] 2026-11-30 (1318) |
| D319 | #1318: a builder turn that ends in an error writes that error as an orch line to `acp.log`, so the log is never empty | [default] 2026-11-30 (1318) |
| D320 | #1318: one rerun of the D167 paid run is allowed after the DNS fix merges and a free pass with the in-jail DNS check is clean; the first run is a launch failure with 0 spent | [stated] 2026-11-30 (1318) |
| D290 | #1412 S1: lel-jail adds user, mount, IPC and UTS namespaces with a minimal read-only root; PID and network namespaces come in later slices | [default] 2026-11-30 (1412) |
| D286 | #1414: `rusty_orch lessons` build defaults: inputs, trigger tests, data class, template, remind-me client, `lesson_written` | [default] 2026-11-30 (1414) |
| D287 | #1414: Nano says start the lessons build with rusty-remind-me #1632 merged but not deployed | [stated] 2026-11-30 (1414) |
| D288 | #1414: `claim_history` shows action marks and their results, so the revert lesson reads merge records from `bbp why --claim` | [stated] 2026-11-30 (1414) |
| D289 | #1414: the lessons remind-me client is http to loopback only for now; https (adding `rusty_tls` to rusty_orch) is ask-first and waits for the live-run step | [default] 2026-11-30 (1414) |
| D298 | #1382 slice 4 splits: 4a gateway/token end-to-end in a test-only `crates/tools/lel_e2e` now; 4b jailed toy agent and egress after #1412 | [default] 2026-11-30 (1382) |
| D299 | #1456: the Survey lens is an optional `survey` config entry; when configured, `lens run` runs one Survey pass per task before the ordinary passes (amended by D302) | [default] 2026-11-30 (1456) |
| D300 | #1456: Survey claims are ordinary `tests`-domain claims with no `answers`: one per intent line (uncapped) plus base-behaviour claims capped by `max_claims` (default 10); accepted like any claim (amended by D302) | [default] 2026-11-30 (1456) |
| D301 | #1456: the Intent lens is a CLI suggestion, `rusty_orch lens intent`, that prints a `bbp human intent` line and posts nothing | [default] 2026-11-30 (1456) |
| D302 | #1456: Survey seeds both: one claim per intent line on every task, plus base-behaviour claims when a baseline exists (amends D299, D300) | [stated] 2026-11-30 (1456, 600) |
| D303 | #1456 / Q72: red greenfield seed tests are written and accepted in a separate seed task before the real one, so they are frozen at open; `--base` skips those profiles | [stated] 2026-11-30 (1456, 600) |
| D304 | #1456: the Survey and Intent lens design is approved as written (D25), including a seed task for every real task, `bbp open --baseline-skip` and `rusty_orch lens seal` | [stated] 2026-11-30 (1456, 600) |
| D305 | #1456 / Q72: the seal proves collected tests by orch running `survey.collect` itself; no report-count schema change | [stated] 2026-11-30 (1456) |
| D306 | #1456: a re-seed inherits evidence for unchanged intent lines from an authenticated parent seal; changed and removed lines' tests go to Nano through `base_test_changed` | [default] 2026-11-30 (1456) |
| D307 | #596 value score weights for stakes and reversibility | [default] 2026-11-04 (#596) |
| D308 | #596 cost counts pending runs from orch's in-flight jobs | [default] 2026-11-04 (#596) |
| D309 | #596 schema and API items are approved | [stated] 2026-11-02 (#596) |
| D310 | #596 value-driven scheduling unparked; work resumes on the approved design | [stated] 2026-11-30 (#596) |
| D311 | #1456: Survey intent-line ids, line refs and reply shape | [default] 2026-11-30 (#1456) |
| D312 | #1456: the Intent lens config entry | [default] 2026-11-30 (#1456) |
| D313 | #1456: Survey's intent-line call may use local providers; the base-behaviour call stays CLI only (narrows D299) | [stated] 2026-11-30 (#1456) |
| D321 | #1412 S2+S4: gateway-only egress for jails, with the gateway holding Nano's Claude login (new `jail.json` `net` field, one live-token spike); ends D166's exception | [stated] 2026-11-30 (1412) |
| D322 | #1412 S2: `net` is `{gateway, listen}`; a pre-namespace forwarder process gets the init's in-namespace listener; `net` stays optional and unwritten by orch until S4 | [default] 2026-11-30 (1412) |
| D323 | #1412: the agent gets its own PID namespace under a reaping init; the mux's group signals reach only the agent, and the launcher passes the pty hang-up on (supersedes D290 item 2) | [default] 2026-11-30 (1412) |
| D351 | lel-jail binds five standard char devices; orch gives each builder a private TMPDIR; the free pass checks a login shell | [default] 2026-12-01 (1412) |
| D352 | The builder prompt names INTENT.md and carries the claim's dependencies and failing profiles; toy runs commit their brief as INTENT.md | [default] 2026-12-01 (1318) |
| D353 | orch doesn't release a mux block whose program it has seen exit, so the row gets no false release note | [default] 2026-12-01 (1318) |
| D324 | #596 slice 1b: `lens run --policy`/`--shadow` take `event` or `value:<N>`; default `event`, no shadow; aging in memory per run | [default] 2026-11-30 (#596) |
| D325 | #596 slice 1b: orch-store `ShadowRecord::v1` in `shadows.mmap`, one row per round when a shadow is set | [default] 2026-11-30 (#596) |
| D326 | #596 slice 1b: `rusty_orch lens shadow` is a read-only divergence and value-percentile report | [default] 2026-11-30 (#596) |
| D327 | #596: the orch-store question records are built in slice 2 ("the board asks") | [default] 2026-11-30 (#596) |
| D332 | #1635: re-running an ended agent block asks each time: resume the saved conversation or start clean | [stated] 2026-11-30 (1635) |
| D328 | #1456: Survey's base call reads a detached worktree of `baseline`, not the operator's checkout | [default] 2026-11-30 (#1456) |
| D329 | #1456: Survey's intent-line call uses only adapters that enforce a tool-less call | [default] 2026-11-30 (#1456) |
| D330 | #1456: Survey's base-behaviour call goes to no cloud provider until the filtered view exists | [default] 2026-12-01 (#1456) |
| D331 | #1456: how `bbp open --baseline-skip` matches and checks profiles | [default] 2026-11-30 (#1456) |
| D333 | #1354: orch-store segments plan defaults: all tables, legacy fold first, per-directory cutover, readers read-only for records, G4 from phase M | [default] 2026-11-30 (1354) |
| D334 | #1354: Nano approves the orch-store segments plan, the two `rusty_orch store` commands (E1) and the legacy fold if Q79 finds the file (E2) | [stated] 2026-11-30 (1354) |
| D346 | #596 slice 2: the five gaps are read from the card's current-epoch scoring evidence, most specific first | [default] 2026-11-30 (#596) |
| D347 | #596 slice 2: a lens's optional `gaps` list routes asks; rotation per gap kind, never the claim's author | [default] 2026-11-30 (#596) |
| D348 | #596 slice 2: an ask is a scheduler-made `Slot::Ask(Gap)` job, offered only to a policy that asks | [default] 2026-11-30 (#596) |
| D349 | #596 slice 2: orch-store `QuestionRecord::v1` in `questions.mmap`, one row per ask that made a call | [default] 2026-11-30 (#596) |
| D350 | #596 slice 2: asks run only under `--policy value:<N>`; a value shadow reports its ask picks but asks nothing | [default] 2026-11-30 (#596) |
| D335 | #1412 live-token spike passed with gaps; S4 waits for a gateway slice that closes the beta-header merge, a reloadable key and token refresh | [default] 2026-12-02 (1412) |
| D336 | #1397 calibration design defaults: horizon stamp, outcome rules, proposal rule, rule-file location | [default] 2026-11-30 (1397) |
| D337 | #1397: calibration design approved; any approved rule change closes the card; claims opens are held to the approved confidence rule | [stated] 2026-11-30 (1397) |
| D338 | #1456: `lens seal` stores nothing; admission recomputes the seal in `rusty_orch builder` | [default] 2026-11-30 (#1456) |
| D339 | #1456: read-only `bbp profile-set` prints the digest-checked frozen profile set without env values; the glob matcher moves to `rusty_bbp::paths` | [stated] 2026-11-30 (#1456) |
| D345 | Token broker for cloud agents: separate service on a separate host; v1 auth is a per-environment bearer plus a repo allowlist, no Mill Board grant check | [stated] 2026-12-02 (general) |
| D340 | #1412 gateway slice: a backend key read from the host CLI's credentials file and re-read when it changes; the gateway never refreshes or writes it; one more live run over 4h | [stated] 2026-12-02 (1412) |
| D341 | #1412: `backendAuth.keyFile {path, jsonPointer}` on `ai` routes, stat-per-request reload, fail closed at startup, last good key at runtime, value never logged | [default] 2026-12-02 (1412) |
| D342 | #1412: an `ai` route that sets `anthropic-beta` appends the caller's features once each; no other caller header passes (PR #2068) | [default] 2026-12-02 (1412) |
| D343 | #1456: how `lens seal` reads human drops, diff owners and paths, runs `collect` and writes the seed commit | [default] 2026-11-30 (#1456) |
| D344 | #1456: the design-builder admission gate applies only when Survey is configured, and `--base` must equal the pinned baseline | [default] 2026-11-30 (#1456) |
| D354 | #1412 over-4h live run: keyFile reload worked live; in this run the host file changed about 17 min after expiry, with 401s seen in between, so S4's switch-over waits for Q85 | [default] 2026-12-04 (1412) |
| D355 | #1412 Q85: a user timer on BaileyAi runs Nano's host `claude` CLI shortly before the login expires so it refreshes ahead of time; approves that timer and its quota only | [stated] 2026-12-04 (1412) |
| D356 | #1412: the refresher is a `systemd --user` timer and oneshot in `rusty_agent_gateway/deploy/`, gated on `expiresAt` (10 min), checked by `expiresAt` advancing; S4 waits for one refresh before expiry and the gateway-deployment yes | [default] 2026-12-04 (1412) |
| D357 | #1570 orchestrator dismiss: archive fields, builder block only, no switch, archive before release | [default] 2026-12-04 (1570) |
| D358 | #1417 design defaults: BBP principal = `lel.lens` (no builder bbp target), e2e test home in rusty_bbp_host, "closed epoch" tested as closed/paused task | [default] 2026-12-04 (1417) |
| D359 | #1417 tool-agents-over-MCP design approved with O1 a (`BBP_CLAIM` pins `bbp mcp` writes to the token's claim) and O2 a (tool-using critics are a new session kind) | [stated] 2026-12-04 (1417) |
| D360 | #1417 gateway e2e test: the `bbp` target's base stdio child is plain `bbp mcp` on the test's own task with an unassigned principal | [default] 2026-12-04 (1417) |
| D361 | #596 Phase A results go in `596-phase-a-result.md`, one section per run; run 1 (toy) keeps Phase A open | [default] 2026-12-05 (596) |
| D362 | #1412 S4 gate (b): the gateway runs as a loopback-only `systemd --user` service on BaileyAi with the `keyFile` login, admitting only orch-minted builder tokens; the signing-key host write approved 2026-12-06; rollout gated on orch's revoked list; D356 gate (a) met | [stated] 2026-12-05 (1412) |
| D363 | #1417 O3: the gateway `bbp` target's base child is a catalogue-only `bbp mcp` mode (`BBP_CATALOGUE=claims`); replaces D360's standing-task base child | [stated] 2026-12-05 (1417) |
| D364 | #1382 slice 5: first PR is the gateway's hash-chained MCP call-log core, unwired; config field and claim posting wait on Nano | [default] 2026-12-05 (1382) |
| D365 | #1382 slice 5: Nano approves both witness carriers: gateway setting `lelPolicy.callLog` (fail closed) and host `finding` notes on a claim in claims mode, non-scoring; a mismatch posts as cited counter evidence | [stated] 2026-12-05 (1382) |
| D366 | #1382 slice 5 PR A: `callLog` directory, per-token/per-session files, where each allow and deny is logged, reason codes, fail-closed behaviour, head file | [default] 2026-12-05 (1382) |
| D367 | #1382 slice 5 PR B: addendum C-R13 and host action `Finding`; PR C posts the witness, PR D adds the overlay and exec-log digests | [default] 2026-12-05 (1382) |
| D368 | #1412 S4: `builder run` gets a required `--gateway <ip:port>`, and the three token flags become required; supersedes D233's optional set | [stated] 2026-12-06 (1412) |
| D369 | #1412 S4: builder `jail.json` gets `net {gateway, listen: 18412}`, `ANTHROPIC_BASE_URL` on that port and the token in `ANTHROPIC_AUTH_TOKEN`; no login in the jail | [default] 2026-12-06 (1412) |
| D370 | #1412 S4: orch drops D318's resolver read root, since a jail with `net` resolves no names | [default] 2026-12-06 (1412) |
| D371 | #1412 S4: no mid-session token refresh; `builder run` refuses a wall clock whose token would outlive the 4 h cap | [default] 2026-12-06 (1412) |
| D372 | #1412 S4: the CLI-against-mock header test runs the real `claude` by hand (`CLAUDE_TEST_BIN`), ignored in CI; first run passed | [default] 2026-12-06 (1412) |
| D373 | #1412 S4: a builder token's `lel.project` (and `sub`'s first part) is the BBP task, not orch-store's board key | [default] 2026-12-06 (1412) |
| D374 | #596 Phase A gets exactly one more $0 shadow run on a real-size task before any freeze | [stated] 2026-12-06 (596) |
| D375 | #596 Phase A run 2 uses a new non-Phase-B `sweep v1` brief on the 1166 machinery, `--max-passes 12`, `task_calls` 150 | [default] 2026-12-06 (596) |
| D376 | #596 Phase A gets one more $0 run with `--shadow value:1` before any freeze; a run that halts before measuring is rerun, not counted | [stated] 2026-12-06 (596) |
| D377 | A board-refused lens post whose content was invalid and that landed nothing fails that job like a provider error; board errors still halt; the run halts once one provider has N refusals | [stated] 2026-12-06 (596) |
| D378 | Refused-post build: typed `PostError.code`, the content-code allow-list, settle as a permanent failure, N = 3 per provider per run, `Halt::Refused` | [default] 2026-12-06 (596) |
| D379 | #1354: slices 1 and 2 may be built as draft PRs before #1649 and #1112; merging still waits | [stated] 2026-12-05 (1354) |
| D380 | #1354 slice 2: orch-store's own test fault for the `migrating` marker's directory sync | [default] 2026-12-05 (1354) |
| D381 | #1354: orch-store has 14 tables and five static readers; a table with no source file stays absent when migrated | [default] 2026-12-05 (1354) |
| D382 | #1354 slice 2: migrate and rollback refuse unknown files, rollback refuses the v1 `assignments.mmap`; `migration.json` contents | [default] 2026-12-05 (1354) |
| D383 | #1354 slice 1: the legacy fold runs in `store migrate`'s preflight, checks every factory, renames the v1 file main-first; `Store::open` keeps the read-through until slice 3 | [default] 2026-12-05 (1354) |
| D384 | #1382 slice 5: call-log reason `key_unavailable` for a jwtAuth key-service 503; rate-limit and body-limit refusals stay unlogged | [default] 2026-12-07 (1382) |
| D387 | #1412 D362 item 6(iii): no auth failure in `toy-1412b`/`c`/`d` (no revert); `toy-1412d` met the turn condition on main + #2155/#2159/#2161, so (iii) passes only on a run from a recorded `main` sha containing them; passed by `toy-1412f` (D394) | [default] 2026-12-07 (1412) |
| D388 | #1412: builders get the `claude-cli` provider's `model` via the session's `settings.json` and `ANTHROPIC_MODEL`; launch refused without one; the gateway does not restrict models | [default] 2026-12-07 (1412) |
| D389 | #1412: the toy-run script reports each builder's end state and fails when no builder stored a candidate (amends D197 item 6) | [default] 2026-12-07 (1412) |
| D390 | #1412: builders run `claude-agent-acp` (renamed adapter, reports usage); tokens_in counts cached input; closes Q68, amends D187 item 2 | [stated] 2026-12-07 (1412) |
| D391 | #723 slice 4: Factory `domains.json` maps tokens to full knowledge files plus standards; orch dropping knowledge over its 8 KiB cap is a known gap (Q94) | [default] 2026-12-07 (723) |
| D392 | #723 / Q94: composed lens prompts get Factory knowledge through short digests (8 KB or less) listed beside each full file; no orch change | [stated] 2026-12-07 (723) |
| D393 | #723: digests at Factory `knowledge/digests/<expert-stem>.md`, frontmatter kept, listed after their full file, 4 KiB cap checked by `tools.check` | [default] 2026-12-07 (723) |
| D394 | #1412 D362 item 6(iii) passed: `toy-1412f` from `main` 689818f0cc1e completed builder turns through the gateway with no auth failure; D166's root stays removed, D101 back in force for builders | [default] 2026-12-07 (1412) |
| D397 | #723: `lel.manifest.json` v1 answers (PR #2210): bindings stay in `lens.json`, no `tools` field, no context-window check, `ai_env_manifest` crate under Ai Env Manager with orch depending on it, unlisted lens gets no knowledge, repo root only | [stated] 2026-12-07 (723) |

## D1. Lenses, not stages

**Decision.** Roles (planner, tester, reviewer, security, operator) become critic lenses that attack one shared artefact at the same time.
**Why.** Factory roles exist because humans can't hold everything at once. For agents, the handoffs only add queues, latency and lost context. The perspectives are the valuable part, not the sequence.
**Rejected.** Sequential role pipelines, including the earlier Factory design of one Claude Code thread per role with approval gates.

## D2. Converge on claims, not conversation

**Decision.** Agents post structured claims and evidence. They do not exchange prose.
**Why.** Prose debate is a human limitation. Structured claims are cheaper, auditable, and can be executed where possible.
**Rejected.** Chat-style debate between agents. Abandoning text altogether: tokens remain the native interface across vendors, and claims stay human-readable for audit.

## D3. The board computes confidence

**Decision.** Confidence is computed by the board from the evidence, as a deterministic Bayesian-style update. Executable evidence outweighs opinion, and agent track records weight the evidence.
**Why.** Agents self-reporting confidence is ungrounded and can be gamed. A deterministic rule is testable and replayable.
**Rejected.** Agents asserting their own confidence. Majority votes.

## D4. Budget is the price of certainty

**Decision.** Allowances scale with the stakes and reversibility of each decision. Work stops early once evidence stops moving confidence. A global ceiling and a circuit breaker cap total spend (#598).
**Why.** A flat token budget overspends on trivial calls and underspends on one-way ones.
**Rejected.** A flat token budget per task (Nano's earlier framing). Spending the whole budget just because it exists.

## D5. Nano writes intent and judges exceptions

**Decision.** Nano writes the intent. The board escalates only irreversible actions, taste calls, deadlocks the evidence can't settle, and budget overruns.
**Why.** Nano said he mostly clicks approve without reviewing. A rubber-stamp gate adds delay and false assurance.
**Rejected.** An approval gate at each stage.

## D6. Keep dissent honest

**Decision.** Adversarial lenses run on different models. Each lens forms its view blind before seeing the others. Agreement must cite a test, property or measurement. A lens that finds nothing is pushed to look harder.
**Why.** Agents sharing a model and a context drift into agreeing with each other.
**Rejected.** One model playing several personas. "Looks good" counting as support.

## D7. Several blind candidates, including a rebel

**Decision.** Open questions go to several models blind. At least one candidate must deliberately depart from the known approach. A question with only one candidate counts as more uncertain. Attacks start only once several candidates exist, and target all of them equally.
**Why.** Nano raised the groupthink concern. If one lens proposes and the others only attack, everything anchors on the first idea.
**Rejected.** One research answer that everyone else attacks.

## D8. The board is the context

**Decision.** Lenses are stateless for each question. For every question, orch assembles: the cached intent and rules, the claim with its evidence and dependencies, relevant settled claims at one line each, and the lens's track record. Builders may keep a short session within one task. Cross-project lessons go in remind-me.
**Why.** This avoids context rot and self-anchoring, makes blind first passes enforceable by construction, and keeps cost low.
**Rejected.** Agents keeping long conversations. Resetting context only at phase boundaries.

## D9. Planning, building and testing are concurrent

**Decision.** Planning, building and testing are activities, not phases. They run together on every claim. The only ordering: intent comes first, irreversible actions last.
**Why.** Phases are a human scheduling device.
**Rejected.** A plan, build, test sequence.

## D10. Research: learn, don't inherit

**Decision.** A research phase runs between the intent interview and the prototypes, and a research lens stays active throughout. Prior art is evidence and a baseline to beat, never a template. Copying code is out. At least one first-principles candidate competes on the same evidence.
**Why.** Nano wanted lessons already learned to be used, without forcing the work into existing designs. The square peg applies to dedup algorithms as much as to the process.
**Rejected.** Starting from a blank page. Following existing tools' designs.

## D11. BBP is a pure protocol

**Decision.** BBP owns the board's rules: claims, evidence, transitions, thresholds, budgets and escalation. Roles, rosters, lenses and model choices live in orch. bbp-core stays independent of orch-core, and the two compose (2026-10-08).
**Why.** In October BBP had hard-coded four roles, which made it one pipeline dressed up as a protocol.
**Rejected.** Roles in BBP. Rebasing BBP onto orch-core's board.

## D12. orch is model-independent, via ports and adapters

**Decision.** orch core defines one port: given a lens's context and claims, return structured evidence. There is one adapter per provider: Claude, OpenAI/Codex, Gemini, local llama-swap. Config binds each lens to an adapter, a model, a tier and fallbacks. Adapters validate output and reject non-conforming replies. JARVIS is the face, not the engine.
**Why.** Model diversity only works if no single model owns the engine. Swapping a model should be a config edit.
**Rejected.** A single-vendor engine. JARVIS as the engine. Vendor logic in orch core.
**Later.** D34 replaced the planned Gemini adapter: v0 runs Claude, Codex and local models.

## D13. No agent-to-agent calls

**Decision.** Every exchange goes through the board.
**Why.** Direct calls would bypass blind first passes, the evidence rules and the audit trail.
**Rejected.** Peer messaging between agents.

## D14. Tool-using agents join through the board over MCP

**Decision.** Agents that use tools (Claude Code, Codex) connect to the board through an MCP server and post claims and evidence themselves. orch calls the simple lenses directly.
**Why.** Tool-using agents don't fit a single request and reply.
**Rejected.** Squeezing tool-using agents into the lens port.
**Open.** How this fits whichever executor D20 settles on.
**Status.** Decided by Nano 2026-11-04: yes, but not before v0 ships. See D60, which supersedes "Proposed".

## D15. Concurrent, event-driven evidence posting

**Decision.** The claims model is built on event-driven, concurrent evidence posting (BBP Phase 2). Any agent posts when it has evidence; subscribed lenses wake and read the delta. The control plane stays serialized.
**Why.** Turn-taking throttles the flow the claims model depends on.
**Rejected.** A turn-based loop. Designing claims on top of turn-taking.
**Prerequisite.** Confirm on main whether Phase 1 is live and how much of Phase 2a has landed (#593).

## D16. Value-driven scheduling is a shadow experiment

**Decision.** Try value scoring, the board asking targeted questions, and fork-and-collapse together, as one system. Run it in shadow mode against plain event-driven scheduling, comparing tokens, time to settle and decision quality (#596).
**Why.** "Loop or event" only answers when an agent acts, not what is worth doing. The value approach is unproven, so it must beat a baseline before it becomes the default.
**Rejected.** Treating loop versus event as the only options. Adopting value scheduling without evidence.

## D17. Build in the rusty_mill monorepo

**Decision.** BBP, orch and Mill Board stay where they are, and the cards land there.
**Why.** They already live in rusty_mill and are tested together. The cards change the contracts between them. There is no forcing function for extraction.
**Rejected.** A new Let Em Loose repo.

## D18. The dedup experiment gets a fresh repo and intent only

**Decision.** The experiment's agents get only the intent. They never see `rusty_fclone`. Studying public tools such as fclones is allowed; copying code is not. `rusty_fclone` is the control.
**Why.** The experiment has to test the process, not reproduce existing code.
**Rejected.** Running the experiment inside rusty_mill. Handing over `rusty_fclone` to rebuild.

## D19. The Factory repo holds process and config only

**Decision.** `baileyrd/Factory` holds the intent template, lens definitions and model bindings. No code.
**Why.** The process can change without a code release.
**Rejected.** Code in the Factory repo.

## D20. No fourth executor

**Decision.** rusty_mill already has three executors: the orch dispatcher with BBP, mill-runner (worktree plus rusty_sandbox), and the super-board robot. The lens runner extends or replaces one of them.
**Why.** A fourth would deepen the duplication the consolidation audit is trying to remove.
**Rejected.** A new standalone executor.
**Resolved 2026-11-02.** The reconnaissance found super-board already retired (2026-10-28), so two executors remain. The lens runner extends orch, next to the dispatcher on orch's existing model port. mill-runner is left alone.
**Reopened 2026-11-04 (D103).** Nano: "Option C [stated]. Agents get mux-hosted ptys. This deliberately reopens D20 and D66; log both as reopened, with this as the reason." (thread message cmsg_01WgyiM31RsSnZTgNuPX2VE42EMPL7EXicY3bTWURHCCkG (2026-11-04T23:51:22Z)). The text above stands until the D103 design is approved; that design must show D20's guarantees still hold with orch deciding and the mux hosting.
**Re-closed 2026-11-05 (D104).** orch is the only executor; the mux hosts ptys. The mux forks an agent only when orch asks and never kills one on its own; each `bbp mod` guarantee maps as in mux-hosted-agents-design.md §3. Nano approved it on decision card cmsg_01WgyiM31RsSnZTgNuPX2VE41VyDsxTHxmCrXAPxQnCpra, 2026-11-05T00:00:23Z.

## D21. Thin slice first, then let it build itself

**Decision.** The order is: the claims model, two or three lenses, a bare inbox, then the dedup experiment. Once that works, it helps build the rest.
**Why.** End-to-end evidence comes before polish, and the slice is the honest test of the idea.
**Rejected.** Building the UI first.

## D22. Ground truth sits outside the agents' loop

**Decision.** Holdout tests are written from intent by a lens that builders never see. A small golden set is signed off by Nano. Calibration is tracked: claims accepted at about 90% should hold about 90% of the time (#597).
**Why.** Agents producing and judging their own evidence can be confidently wrong. A false 92% is worse than an honest 50%.
**Rejected.** Trusting agent-written tests alone.

## D23. Defer existing code and the smaller gaps

**Decision.** Existing code, sandbox and data boundaries, intent versioning and runaway cost go on #598. Lessons, gameable track records, maintenance and replay go on #599. Neither blocks v0, but existing code is the biggest risk for real projects.
**Why.** Further gap-hunting had diminishing returns. The remaining gaps will show up when the system runs.
**Rejected.** Designing every gap before building anything.

## D24. Audit remind-me before building

**Decision.** Audit the existing `project` field and the `remind_me_project` tool for active-project filtering before building anything new (#592).
**Why.** The capability may already partly exist. Writes from the remote connector come back with `project: null`.
**Rejected.** Building a new mechanism straight away.

## D25. Design first on every card

**Decision.** Each card posts a design or report for Nano's approval before any implementation. Schema and API changes are flagged.
**Why.** This matches Nano's working agreement, and these contracts are expensive to change.
**Rejected.** Implementing straight from the card text.
**Changed for M1 2026-11-12 (D130).** Nano approved M1's design steps (#1092, #1123, #1124, #1166) as one batch of runbooks and config, so those cards need no per-card design approval. D25 stands for every other card.

## D26. The name is Let Em Loose

**Decision.** The project is called Let Em Loose. A suggested tagline: loose, but on evidence.
**Why.** Nano chose it.
**Rejected.** "Beyond the Software Factory", which is kept as the concept doc's subtitle.

## D27. Claims sit beside the stage lifecycle

**Decision.** BBP's task lifecycle (planning, build, test, review) is itself the factory pipeline. In v0, claims are an opt-in mode per task: claims-mode tasks skip the stage lifecycle, and stage-mode tasks are unchanged. Evidence posts need no turn; the one-live-turn rule stays for state changes, budgets and approvals.
**Why.** Additive, so nothing existing breaks. Retiring the lifecycle is a later, separate decision once claims have proven themselves.
**Rejected.** Replacing the lifecycle in v0. Lifting the one-live-turn rule for every write.

## D28. Replay determinism, not order independence

**Decision.** The guarantee is that the same log always replays to the same outcome. Settling depends on arrival order, which the log records. Settled claims keep taking evidence: an executed contrary result reopens a claim into a fresh epoch, where it must re-earn its settlement, and a claim already acted on escalates instead. A passing run reopens a dropped claim the same way. A claim that has been superseded stays closed.
**Why.** Order independence could not hold once claims settle at a threshold. Refusing evidence after settling would stop holdouts and golden sets from catching a wrong settlement.
**Rejected.** Order independence. Refusing evidence once a claim settles.

## D29. Scoring and budget defaults

**Decision.** Confidence is a whole-number score.

| Setting | Value |
| --- | --- |
| Accept | 8 (90%) for low and medium stakes; 12 (about 96%) for high stakes and irreversible claims |
| Drop | -8 (10%) |
| D385 | #596 Phase A closed: #708 `min_value` 800; Phase B value policy frozen (D307 weights, `value:1` arm, Q82 aging, Q86 gap order and rotation) | [stated] 2026-12-07 (596, 708) |
| D386 | #596 Phase B paired runs: Nano's separate spend authorization under D38, within its ceilings; ADR-0021 admission and no-overage checks still apply at launch | [stated] 2026-12-04 (596) |
| D395 | #1635: prerequisites may add optional fields to the stored `builder_session` under v1 (superseded by D396) | [stated] 2026-12-07 (1635) |
| D396 | #1635: the launch fence is stored in a new `builder_launch` table with its own v1 tag; `builder_session` untouched | [stated] 2026-12-07 (1635) |
| D398 | #1635: re-running an ended agent block starts from the card (`rusty_orch builder rerun`); no long-lived orch owner process | [stated] 2026-12-08 (1635) |
| D399 | #1635: the mux relays an ownerless agent block's re-run to an opt-in keyless standing watcher that execs `rusty_orch builder rerun` | [stated] 2026-12-08 (1635) |
| D400 | #1635: `rusty-mux-ctl supervise` passes the requester to COMMAND, does not validate the card, and runs one re-run per block at a time | [default] 2026-12-08 (1635) |
| D401 | #1382 slice 5: PR C is the orch call-log verifier and host findings; the ACP mismatch evidence splits to PR C2 | [default] 2026-12-08 (1382) |
| D402 | #1382 slice 5 PR C: `rusty_orch builder run|rerun` gets an optional `--call-log <dir>`; orch posts the witness after the result is saved, only after the token is revoked and teardown confirmed, best effort | [stated] 2026-12-08 (1382) |
| D403 | #1635: a one-shot `rusty_orch builder reconcile` command and an additive mux idempotency-key field on `own.launch` are approved (reported) | [stated] 2026-12-08 (1635) |
| D404 | #1635: the `builder_launch` record gains a `keyed` flag (new v2 tag); a keyed opened row with no block under its key may be aborted, an unkeyed one never (v2 tag was the historical proposal; shipped as a keyed sidecar table, #2257) | [stated] 2026-12-08 (1635) |
| D~lel:1354:switch-approved | #1354: Nano approves slice 3, the switch to segment stores (E3); merging still waits on #1649, #1112 and the rehearsal report | [stated] 2026-12-08 (1354) |
| D~lel:1354:switch-defaults | #1354 slice 3: static readers open segments under the dir lock; old layout detected by file name before any open; `Store::revision` returns `Result` | [default] 2026-12-08 (1354) |
| D~lel:1354:merge-before-1649-1112 | #1354: slice 3 merges once CI is green and Nano has the rehearsal report, without waiting for #1649 or #1112 (supersedes D379 for slice 3) | [stated] 2026-12-08 (1354) |
| Executed test | pass +4, fail -8; strength fixed at 1 |
| Cited source | weight 2, through a `source` artifact |
| Opinion | can never reach accept |
| Authors | at least 2 distinct authors to accept |
| Stuck | the last 6 evidence posts moved the score by 2 or less in total: escalate |
| Budget unit | one evidence post or one candidate run |
| Budget per claim | 8, 16 or 32 units for low, medium or high stakes; doubled if irreversible |
| Track records | recorded, not used as weights in v0 |

Storing a candidate that names a claim starts its run, which costs one unit and runs only in the sandbox. `sole_candidate` is a fact recorded in BBP; what to do about it is orch's decision.
**Why.** Two independent passing tests reach accept; one counterexample weighs as much as two passes, because a failure falsifies and a pass only supports. High-stakes claims need a third test.
**Rejected.** Probability floats with author-rated strength (one author could make a failure worth -24). A single accept line for every stake.

## D30. A failing test blocks acceptance

**Decision.** Automatic acceptance is blocked while failed profiles remain for the current candidate in the epoch; explicit human `accept` or `choose` can override this block under C-R8. Only a passing run that includes the failed profiles clears it. The host freezes the profile set when a task opens, in a host-only file, and records its hash in `task_opened`; the runner and the report check refuse any mismatch. A new candidate inherits the block until its own passing run includes those profiles. A reopened claim starts out blocked. A candidate whose diff changes or deletes listed test files cannot clear a block unless a different principal endorses the test change with cited support.
**Why.** Without the block, enough passes from other authors could accept a claim while a real failure stood. The rest closes the ways around it: dropping the test from the rerun, editing the profile, or editing the test.
**Rejected.** Score-only treatment of failures. Tracking individual tests, which would need a report schema change.
**Known limit.** Rust unit tests inside source files are not caught by the path check. The holdout suite (D37) covers this.

## D31. Superseding a claim

**Decision.** Any claim can be superseded, open or settled. The replacement takes effect only once the new claim is itself accepted; until then both stay live. Superseding a claim that was already acted on needs Nano's accept in the inbox, and the action record is kept.
**Why.** A badly worded open claim needs to be replaceable, but posting a replacement must not let an agent escape a failing test.
**Rejected.** Immediate supersession. Superseding settled claims only.

## D32. When a dependency collapses

**Decision.** Dependents that nothing has acted on reopen automatically. If the dependency was dropped, those dependents are voided in the same step and stay visible, so they can be re-proposed with new dependencies. Only dependents already acted on escalate. A new claim cannot depend on a dropped one.
**Why.** Escalating every collapse would flood the inbox with decisions that don't need Nano.
**Rejected.** Escalating every collapse. Automatically voiding claims that were already acted on.

## D33. Action marks and held reruns

**Decision.** Before acting on a claim, the host records a mark ("about to merge X") against the epoch it saw. If contrary evidence got in first, the mark is refused and nothing happens. A marked claim counts as acted on even if the host crashes; a mark with no recorded outcome after 1 hour (configurable) escalates for reconciliation. When the budget is spent, a rerun requested by an agent is refused, and one requested by a human becomes a budget escalation in the inbox. The old run stays valid either way.
**Why.** Without marks, a merge racing a failing test could lose the record that the claim was used. A human should never be silently blocked by a budget.
**Rejected.** Acting without a mark. Refusing human reruns outright.

## D34. Lenses, providers and local models

**Decision.**
- **Providers in v0:** Claude, Codex and local. The hard-coded provider list in orch core becomes a config-driven registry. A new `orch-openai` crate (one crate per adapter, as orch already does) talks to llama-swap, and plain HTTP is allowed only to loopback and private addresses. Gemini joins later through the same adapter over HTTPS. Per ADR-0019, old provider variants decode to IDs without rewriting stored history; new snapshots, including a resumed goal saved again, write `Id(String)` under schema v1. Older binaries cannot read those new snapshots and report them corrupt. Rollback therefore means not resuming, or discarding, goals saved by the newer version; read compatibility is not write/rollback compatibility.
- **Lenses:** each new question gets three blind Architect proposals on three models (Claude, local, and a Codex rebel; which model is the rebel is config). Research, Adversary and Operator follow. The lens asked about a claim rotates across the eligible lenses and models, and is never the claim's author.
- **Local models:** Operator on Qwen3.6-35B-A3B; gpt-oss-120b as the local high tier for sensitive or contested claims; 32k context to start.
**Why.** The Gemini CLI was discontinued, and every existing adapter is a CLI. One OpenAI-compatible adapter covers llama-swap now and Gemini later. Rotation and author exclusion keep the old "the reviewer is never the builder" rule.
**Rejected.** A Gemini adapter in v0. A fixed lens per kind of question.

## D35. The inbox is a read view over BBP in Mill Board

**Decision.** The inbox is a read view over BBP served by Mill Board. Nothing is copied into rusty_tick, because an escalation is a decision, not a task (ADR-0012). Mill Board reads only through the host's `bbp` command, never BBP's files, so in v0 it runs on the orch host. Each card shows the claim, confidence, budget, reason, the top two supporting and contrary evidence items, and a dry run computed by the pure engine. Actions:
- **Approve:** behavior depends on the escalation reason, as `plan` and `plan_task` specify. A claim-budget approval adds one `base(c)` (stakes and reversibility included), then reopens the claim into a fresh epoch; it does not accept it or clear failed profiles. A held rerun approval adds one `base(c)` and starts that rerun. A whole-task approval adds each exhausted total's own opened allowance to its current limit, then resumes the task; it uses no claim-tier amount and accepts no claim. Totals already replenished on a partial retry are not extended again. An irreversible-action approval accepts without adding budget. An unconfirmed action's Approve records the mark's outcome as `done`.
- **Reject:** drops a claim, withdraws a held rerun, records an unconfirmed action as `aborted`, or cancels a whole task with a required reason, according to the escalation. Dropping an acted-on claim also creates a "Remediate" card carrying the dry-run diff.
- **Choose:** for a stuck question with candidates (including a taste call), Nano picks one; the chosen one is accepted and the rest dropped, in one step.
- **Refine intent:** records a human clarification linked to the displayed brief, then reopens the claim; for a paused whole task it extends exhausted totals and resumes instead. Recorded so it can become an intent version under #598.

Every preview and mutation uses the task revision read for the displayed escalation. The CLI adapter supplies `--rev` and advances the expected revision only after each committed step; stale work is refused and must be re-read/previewed. Approval concerns that exact claim/action snapshot and its displayed brief, candidates, evidence and dry-run result. It is not append-only confidence evidence or blanket permission for later actions or a refined intent. C-R8 human acceptance and C-R9 epoch-fenced action marks remain distinct from executing an external action. Formal intent versioning is still #598; this guide does not claim a new intent-version field or separate dry-run signature exists.

No push notifications in v0. Sorting uses BBP facts: irreversible first, then oldest.
**Why.** One source of truth, and Mill Board already has admin gates, MCP and a web UI.
**Rejected.** Storing escalations in rusty_tick (this reverses the earlier recommendation in QUESTIONS Q21). Approve and Reject only.

## D36. Value scheduling lives in orch, with a pre-registered rule

**Decision.** The value score, "the board asks" and fork-and-collapse all live in orch behind a `Policy` trait, with no BBP change. Fork-and-collapse only starts after #600, on reversible claims, with two sandboxed branches capped at 2 units and 30 minutes each. On a tie, the simpler or cheaper branch wins and the reason is recorded; it goes to Nano as `choose` only if the intent marks it as taste. Evaluation runs in shadow mode first, then paired runs on five intents. Value scheduling becomes the default only if (a) its holdout result is no worse on all five (at most one more failing holdout test than the baseline), (b) it uses at most 80% of the baseline's tokens on at least four of five, and (c) total escalations are no higher than the baseline.
**Why.** The score is a scheduling policy, not a board rule, so it can change without touching replayed logs. Five runs is a small sample, so quality and Nano's time are not traded for savings.
**Rejected.** Exposing the score from BBP for sorting the inbox. A rule that allows worse quality on one intent.

## D37. Holdouts, protected tests, golden sets, calibration

**Decision.**
- **Holdouts:** a second frozen profile suite, written from the intent alone by a holdout lens on a model no builder uses (config is refused otherwise). Only the holdout lens can run it, on the same base and diffs as the current candidate. For a task opened with holdouts, automatic acceptance of a claim with a candidate also needs a passed holdout run bound to the current candidate tree and suite digest; explicit human accept/choose remains the override. Builders see only profile names and pass or fail counts.
- **Protected test paths:** a candidate whose diff touches one is refused, with the paths named. A real test fix goes in as its own `tests` claim, which a different lens must support. This replaces the interim rule in D30.
- **Holdout versions:** a new version needs Nano only when an existing holdout test is removed or changed; pure additions are adopted automatically.
- **Golden sets:** in the Factory repo at `golden/<intent>/`, with a `MANIFEST` and `SIGNOFF` containing `digest`, `signer` and `date`. As **Golden sets** in the claims addendum specifies, the host checks the manifest's file hashes and the signoff's exact set digest, refusing `bad_golden` on mismatch. This is human digest-attestation: Nano's endorsement must be obtained through the human review process. CODEOWNERS routes reviews and may require them when branch protection is configured; it does not prevent another writer creating the file or authenticate its author. The host's digest check detects changed content or a stale mismatched signoff, but neither file presence nor a matching copied/forged signer label proves Nano's identity. Cryptographic signer authentication is not part of the accepted v0 contract. Private fixtures from Nano's drive are recorded as hashes only and mounted read-only. Golden cases run as `golden:` profiles inside the holdout suite.
- **Calibration:** orch-store records each accepted claim as held, reversed or unknown, at a 14-day horizon, with a hold rate per score band and nothing proposed below 20 claims per band. It is informational in v0. `rusty_orch calibrate` proposes changes that Nano approves, and they apply only to tasks opened afterwards.
**Why.** Agents that write and judge their own tests can be confidently wrong. Quietly restoring tests would hide the fact that an agent tried to change them.
**Rejected.** Restoring protected paths from base. Using track records as weights in v0.

## D38. Phase B intents and spend

**Decision.** The five Phase B intents are `dedup-lite`, `tick-lite`, `vt-grid`, `gate-board` and `frag-check`, each a cut-down version of an existing project. `dedup-lite` is a benchmark, not the #600 experiment. Acceptance lines describe observable behaviour, never method: for example, "two concurrent writers never corrupt the store and neither write is lost", not "temp file then rename". The `dedup-lite` timing target is 2 seconds on Nano's desktop, warm cache, median of 5, both arms on the same host. Taste domains: `cli-output` in tick-lite and `api-shape` in gate-board. Planning ceilings, pending separate spending authorization: $200 in total for Phase B, a $25 hard cap per run, and a pause to report if the first paired intent costs more than $40. These ceilings and BBP budget extensions authorize no billed provider use. ADR-0021 rejects any nonzero configured v0 rate; subscription calls also require the operator-controlled no-overage assertions and host admission checks linked above. A ceiling does not bypass admission, authorize a live call, or permit enabling credits/overages.
**Why.** Small, checkable intents with exact reference implementations keep a five-sample comparison meaningful.
**Rejected.** Method-prescribing acceptance lines. Swapping `vt-grid` for a fuzzier intent.

## D39. remind-me gets an explicit project parameter

**Decision.** `remind_me_add`, search and capture get an explicit `project` parameter, and the remote connector sends it. The proposed write to existing records is on hold until Nano has seen exactly which records it changes.
**Why.** The project was guessed from the caller's working folder; the remote connector has none, so it came out null.
**Rejected.** Guessing the project from other fields.

## D40. Build the slice before designing more

**Decision.** The reported build order after #597 was the #593 engine first, test-first from the claims traces, on its own PR. This is a historical sequence, not an instruction or permission to start implementation. Check current main and the separately approved per-card contracts before selecting work; #598 and #599 were not designed at this concept checkpoint.
**Why.** They don't block v0 (D23), and the slice will show which gaps actually matter.
**Rejected.** Designing every card before building any.

## D41. Gate on code erosion, not only behaviour

**Decision.** A small, pure metric, `rusty_erosion`, scores two things in basis points: how much cyclomatic complexity sits in functions above CC 10 (concentration) and how many tokens sit in repeated, normalized 50-token windows (duplication). It runs as an `erosion` profile in the task's frozen profile set and compares the candidate with the pinned baseline, not the absolute level. A candidate over the limit fails that profile, so the existing failing-test block (D30) stops acceptance. There is no BBP schema change. A claims task opens only with an erosion profile or a recorded opt-out, both covered by the profile digest.
**Why.** Every other gate checks behaviour, so a candidate could pass them all while the code got worse. SlopCodeBench (arXiv 2603.24755) found that happens in about 3 of 4 agent trajectories, and that quality prompts lower the starting point but not the rate of decay. Measuring against the baseline means existing code is not punished for mess it already had.
**Rejected.** Relying on the Architect lens prompt alone. A new BBP evidence kind for erosion.

## D42. Erosion limits come from our own history

**Decision.** The limits are calibrated from erosion deltas on rusty_mill's merged human PRs. During report-only, the profile always passes and the deltas still go in the log. Report-only lasts 2 weeks or 10 tasks, whichever comes first. At expiry, if thresholds are not approved, pause opening new affected tasks and send the calibration numbers to Nano for approval; do not extend report-only indefinitely or invent limits. Tasks already open retain their settings, frozen profile definitions and profile digests, including report-only behavior if that is what they opened with. Approved thresholds apply to newly opened tasks. The expiry behavior is the recorded owner choice linked above.
**Why.** Fixed numbers would be guesses. The repository's own human history is the fair baseline. The time box stops report-only from becoming permanent.
**Rejected.** Starting with fixed limits.

## D43. No erosion-specific override; budget approval is separate

**Decision.** v0 adds no erosion-specific override mechanism. A better candidate with a qualifying passing run can clear the failed profile. If its claim budget is exhausted, inbox budget Approve funds another attempt and reopens the claim (D35); the failed-profile block remains. Overriding the failure instead requires a separate explicit, revision-fenced human `accept` or `choose` under C-R8, with the failing profiles visible. Budget approval alone cannot do that. An erosion escalation shows the change in each metric and the three worst-affected functions.
**Why.** The existing human acceptance override needs no BBP change; it is a different action from extending a budget. The deltas and the worst functions let Nano judge without opening the diff.
**Rejected.** An `erosion` claim domain endorsed by another principal, like `tests` (D37). That stays available for v1 if overrides become common.

## D44. Scheduled cleanups pay erosion down

**Decision.** orch writes a `consolidate` intent when the cumulative erosion since the last cleanup reaches half the limit, or after 5 accepted claims, whichever comes first. A cleanup must keep the frozen suite and the holdouts (D37) green. The owner-approved cleanup predicate is `delta_concentration <= 0` and `delta_duplication <= 0`, with at least one delta strictly negative. One metric must improve and neither may worsen; requiring both deltas to be negative would be impossible at a zero floor. If both baseline metrics are already zero, skip the scheduled cleanup and record the reason rather than open an impossible task. This cleanup predicate is separate from ordinary calibrated erosion limits and does not change existing tasks' frozen profiles.

Worked examples (concentration, duplication, in basis points):

| Baseline | Candidate | Cleanup outcome |
| --- | --- | --- |
| (100, 0) | (80, 0) | Pass: concentration improves, duplication stays at zero |
| (0, 100) | (0, 80) | Pass: duplication improves, concentration stays at zero |
| (100, 100) | (80, 101) | Fail: duplication worsens |
| (100, 0) | (100, 0) | Fail: neither improves |
| (0, 0) | — | Skip cleanup; both are already zero |

**Why.** Prompts don't slow the decay. Human repositories decay less because people refactor, so the schedule makes that habit explicit and gives it a budget.
**Rejected.** Waiting until a gate blocks before cleaning up.

## D45. Rust only; unmeasured code is reported, not failed

**Decision.** v0 measures Rust only. Other languages are added when a real task needs them. Non-code files (md, toml, yaml, json and similar) are ignored. Code in an unsupported language is marked `unmeasured` on the claim and in the report, and counted in calibration, but it does not fail the profile or escalate. Known limit: the metric can be gamed, for example by splitting functions or renaming. It is a heuristic, and calibration watches for gaming, such as function count or total CC rising while concentration falls.
**Why.** No speculative language support. Recording `unmeasured` keeps the blind spot visible without sending every mixed-language change to Nano.
**Rejected.** Treating unmeasured code as a failure. Supporting Python before a task needs it.

## D46. Three-tier escalation for design questions

**Decision.** A design question is answered when the record (this file, the handoff pack, remind-me, Nano's standing principles) settles it; implementation detail gets a logged `[default]`; only intent, scope or taste, or anything that would reverse a `[stated]` or `[agreed]` decision, goes to Nano.
**Why.** Nano was relaying design questions between Claude sessions by hand.
**Rejected.** Asking Nano whenever a thread is unsure.
**Tag.** [stated] · remind-me: mem_8d9722c4207840afa0df9e187897055d
**Source.** Nano's handoff prompt, 2026-11-03.

## D47. Ask the project expert before Nano

**Decision.** Threads and the orchestrator consult the `let-em-loose-expert` subagent before asking Nano any Let Em Loose design question.
**Why.** The expert holds the design context; Nano only sees what it can't answer.
**Rejected.** Threads asking Nano directly.
**Tag.** [stated] · remind-me: mem_9645385181204711adf0e4bb1b035c4d
**Source.** Nano's handoff prompt, 2026-11-03.

## D48. Never invent a decision

**Decision.** Anything that can't be sourced goes in `handoff/OPEN_QUESTIONS.md`, not into an answer or a decision.
**Why.** A made-up decision looks settled and is worse than an honest gap.
**Rejected.** Filling gaps with plausible answers.
**Tag.** [stated] · remind-me: mem_6c172130fa684069ba0f11f1cca63916
**Source.** Nano's handoff prompt, 2026-11-03.

## D49. The handoff pack is scoped to the project folder

**Decision.** The pack lives in `docs/projects/let-em-loose/handoff/`, the subagent in `.claude/agents/let-em-loose-expert.md`, and the CLAUDE.md rule applies only to Let Em Loose paths and cards.
**Why.** rusty_mill is a monorepo hosting many projects; the v1.2 template assumes one project per repo.
**Rejected.** `docs/handoff/` at the repo root, and a generic `project-expert` name.
**Tag.** [default] · remind-me: mem_5eae422a1d394844951db4a0446cf92c

## D50. One decision log, D-numbering continues

**Decision.** This file stays the only decision log. `handoff/DECISIONS.md` points here and new entries continue at D46.
**Why.** Two logs would drift.
**Rejected.** Copying D1–D45 into the pack.
**Tag.** [default] · remind-me: mem_7c60a2deca2b4004a90a58f221fb518d

## D51. The expert is the single writer of settled answers

**Decision.** Callers pass Nano's answers back to `let-em-loose-expert`, together with where he said them. The expert writes one `remind_me_add` and then one entry here, both carrying a stable key, and ticks `handoff/OPEN_QUESTIONS.md`. Callers never write either.
**Why.** A single writer with a key keeps each answer recorded once. This is best effort: concurrent sessions or a crash between the two writes can still duplicate an answer, and the key is how the next run reconciles it (#1445 review).
**Rejected.** Each thread recording its own answers.
**Tag.** [default] · remind-me: mem_df536a0f908b40db9fdb87196ba62e35

## D52. rusty_erosion location and core/adapter module split

**Decision.** The crate lives at `crates/tools/rusty_erosion` (`[package.metadata.rusty_mill] layer = "tools"`, added to the workspace `members` next to `crates/tools/rusty_baseline`). `src/core/` is the pure domain core: no I/O and no `tree_sitter` import. `core/mod.rs` holds the input types (functions with path, name and CC; token streams) and the integer basis-point results, `core/concentration.rs` the CC-above-10 share, `core/duplication.rs` the normalized 50-token-window share. `src/adapter/` is the tree-sitter side: `adapter/mod.rs` classifies files (Rust, non-code ignored, other code `unmeasured`) and skips `#[cfg(test)]` and `tests/`; `adapter/rust.rs` parses with `tree-sitter-rust` into the core's types (CC per function, identifier- and literal-normalized tokens). The `erosion` bin (`src/main.rs`: `git cat-file` reads and the baseline compare) comes with the profile slice, not slice 1.
**Why.** `rusty_baseline` is the nearest analog, a measurement lib plus bin under `crates/tools`. The split mirrors the design's "pure core plus a tree-sitter adapter" (erosion-gate-design §2), keeps the core testable on fixed fixtures (§10), and lets #705 add `adapter/python.rs` without touching the core. A path or module move is cheap to reverse.
**Rejected.** `crates/libs/` (no existing family fits; it is a tool run as a profile). Two crates for core and adapter (more workspace churn for no consumer). Putting it under `rusty_bbp_host` (the metric is independent of the host).
**Tag.** [default] · remind-me: mem_9d2be473f22f458a89532eac5e3b6363
**Key.** lel:704:rusty-erosion-layout
**Source.** Caller question from the #704 slice 1 build thread, 2026-11-03; erosion-gate-design §2, §9, §10; card #704 Build 1.

## D53. One host: everything deploys on BaileyAi

**Decision.** The BBP host, claims runs, shadow-run tooling, the daily watcher, `orch-runner` and the `lel-codex` container all run on BaileyAi. The agentos container on the MS-01 (LXC 107) is dropped. Supersedes the card #598/#599 note of 2026-11-02 22:08Z (mem_f7c9785174124786b33031d3cc1407bc).
**Why.** Nano resolved the conflict between that card note and his 2026-11-03 voice answer by choosing BaileyAi, where llama-swap already runs.
**Rejected.** agentos on the MS-01 with BaileyAi as fallback.
**Tag.** [stated] · remind-me: mem_5862c484286b46c9a3ff25d6ff2fde7e
**Key.** lel:general:one-host-baileyai
**Source.** Nano's saved record (cap_58e514f9f3d94b3da5d26c0b8a118dd3; dialog mem_77a1f7b27e1340d8a644b8b2062b8f6d, 11-03 "Nano chose all on BaileyAi"; summary mem_eb16b0dea2394f46990c384f69a2ac41 "all deployment on BaileyAi"), pointed to in thread message cmsg_01WgyiM31RsSnZTgNuPX2VE4E2HeirtwhX9Qh6porRyDds (2026-11-04). Staged as R1 in PR #1446.

## D54. Lens shell reaches BBP through one `bbp mcp` session per lens

**Decision.** The `rusty_orch lens run` shell spawns one `bbp mcp` stdio JSON-RPC child per lens for the run (`BBP_SESSION=yes`, `BBP_PRINCIPAL=<lens id>`) and uses its claims tools: `claims_delta` to wake, `claim_card` and `claim_line` for the card and settled lines, `post` for claims and evidence. `claim_card`'s `EvidenceView` carries author, direction, kind, delta, epoch and scoring but no note, so the shell fills each evidence note from an incremental `read(after)` on the same session, cached by message id (one read per wake, not per claim).
**Why.** Design rev 3 §5 makes each lens a BBP principal with one session credential, and §6 steps 1 and 7 call `claims_delta` and post with that credential; `bbp mcp` is the only existing credentialed claims path, so this needs no BBP change and keeps the session's `read_messages` filtering. A child process per lens is cheap to replace.
**Rejected.** New finite `bbp` CLI subcommands for claims views and lens posts (new public CLI surface, ask-first). Linking `rusty_bbp` and opening `FsStore` in-process (bypasses the host's credential and visibility path). Adding `note` to `claim_card` (public API change to the addendum's card, ask-first; open question).
**Tag.** [default] · remind-me: mem_fc34b139927341aabc53a249d2427f81
**Key.** lel:594:lens-shell-bbp-transport
**Source.** Caller question from the #594 shell slice, 2026-11-04; 594-lens-runner-design.md §5, §6; bbp-claims-addendum.md § Reads, delta and subscriptions and R11; `rusty_bbp/src/claims.rs` `EvidenceView`/`ClaimView`; `rusty_bbp_host/src/mcp/claims.rs`.

## D55. Orch-originated intents are parked

**Decision.** Neither the narrowed v0 nor the full design in orch-intents-design.md is approved. D44 cleanups open as already planned: orch writes the `consolidate` intent at half the drift limit or after 5 accepted claims, with no origin header, no `rules.toml` modes, no host rule check and no `would_open` table. Revisit when a second task-opening rule appears. The implementation defaults proposed for that design (key `lel:general:orch-intents-defaults`) were never adopted and don't apply.
**Why.** Only D44 opens tasks today. #597 re-checks, #599 maintenance and #598 seeding all post into tasks that already exist, so an origin/mode mechanism would have one user.
**Rejected.** The narrowed v0 (origin only for `consolidate`, through a separate host entry with modes off|auto). The full design (general origin header, rules engine, observe mode with a `would_open` table and `rusty_orch rules report`).
**Tag.** [stated] · remind-me: mem_8727494da22f471998b4df97302c8de6
**Key.** lel:general:orch-intents-parked
**Source.** Nano chose "Neither, park it" on a decision card in thread "Discuss Let Em Loose design", 2026-11-03T22:54:11Z; mem_b6859bf1682b4b8c804edc23342f6746 (dsh-superagent review).

## D56. Windows-specific #600 behaviour is tested by a Windows shadow run and golden cases

**Decision.** Windows-specific behaviour of the #600 dedup intent (mapped drives, UNC paths) is covered by a read-only shadow run on Nano's Windows machine plus golden cases he signs off there. The Linux sandbox covers everything else. Each Windows-specific intent line must map to one of these, or it counts as untested.
**Why.** Claims runs execute only in the Linux sandbox, which can't exercise Windows path behaviour.
**Rejected.** Treating the Linux sandbox as enough for Windows paths.
**Tag.** [stated] · remind-me: mem_b33951241b4740a2b44f9cd73a09e2fe
**Key.** lel:600:windows-shadow-run-golden
**Source.** Nano's saved record (cap_58e514f9f3d94b3da5d26c0b8a118dd3; dialog mem_77a1f7b27e1340d8a644b8b2062b8f6d, 11-03 "a Windows shadow run plus golden cases for #600"; summary mem_eb16b0dea2394f46990c384f69a2ac41), pointed to in thread message cmsg_01WgyiM31RsSnZTgNuPX2VE4E2HeirtwhX9Qh6porRyDds (2026-11-04). Staged as R2 in PR #1446.

## D57. #596 adds an erosion pass rule: no worse than baseline on 4 of 5 runs

**Decision.** The #596 pre-registered decision rule gains a fourth criterion: the treatment arm's erosion delta is no worse than the baseline arm's on 4 of 5 runs. It sits beside holdout 5/5, tokens ≤80% on ≥4/5 and escalations ≤ baseline (erosion-gate-design §6).
**Why.** Value scheduling must not win by writing messier code. Pre-registering it before Phase B runs keeps the comparison honest.
**Rejected.** Leaving erosion out of the #596 rule.
**Tag.** [stated] · remind-me: mem_bff2870445d746e7b1b11f34cd9bb88e
**Key.** lel:596:erosion-criterion
**Source.** Nano, thread message cmsg_01WgyiM31RsSnZTgNuPX2VE4UtGWmEuydpHpmL6uyyvn7t (2026-11-04T11:58:44Z), answering the numbered list in cmsg_01WgyiM31RsSnZTgNuPX2VE48CSJZ2CFK5Xom7dXjiyN1X, item 1 "Yes". OPEN_QUESTIONS Q2.

## D58. #599 §6 schema and API changes approved

**Decision.** The changes listed in 599-gaps-design.md §6 are approved: BBP `claim_history` and its `Step` type (read-only, no log change); `bbp why --claim/--at/--task`; a `canary` run on a released ref; `rusty_orch lessons`, `rusty_orch watch` and `rusty_orch lens why`; orch-store tables `lesson_written`, `lens_record` (replacing #594's unimplemented counts) and `watch_finding`; the `Watch` port with `cargo-deny`, `cargo-update`, `toolchain` and `canary` adapters (CLI calls, no new crates); Factory `apps/*.json`, the watched-versions file and `watch_usd`. remind-me needs no change, but check before building that its HTTP add route carries `project`; an additive fix there is flagged then.
**Why.** All additive and dependency-free; this clears the ask-first schema/API gate for #599.
**Rejected.** Holding §6 for further review.
**Tag.** [stated] · remind-me: mem_69ede4b656794a0d8301818a68ce1957
**Key.** lel:599:section6-approved
**Source.** Nano, thread message cmsg_01WgyiM31RsSnZTgNuPX2VE4UtGWmEuydpHpmL6uyyvn7t (2026-11-04T11:58:44Z), answering the numbered list in cmsg_01WgyiM31RsSnZTgNuPX2VE48CSJZ2CFK5Xom7dXjiyN1X, item 2 "Yes" (the question: "approve the new commands, tables and `Watch` port listed in its §6"). OPEN_QUESTIONS Q3.

## D59. #598 §6: task_paused, intent_revised and data classes approved

**Decision.** Approved from 598-gaps-design.md §6, as named in the question: the host write `task_paused { reason, detail }`, which moves the task to `escalated`; the human operation `intent_revised { brief, affects }` with the `intent_version` fold (omitted `affects` means `all`, an empty one is refused `bad_affects`); data-class labels, where `internal` may go to cloud models and `sensitive` stays local. The other §6 items weren't in the question; Nano approved them later the same day (D62).
**Why.** Schema and API changes are ask-first, so approval covers only what Nano was shown.
**Rejected.** Reading the "Yes" as approval of all of §6.
**Tag.** [stated] · remind-me: mem_eddc237646b843bd8069a0e7a86047a6
**Key.** lel:598:section6-named-items-approved
**Source.** Nano, thread message cmsg_01WgyiM31RsSnZTgNuPX2VE4UtGWmEuydpHpmL6uyyvn7t (2026-11-04T11:58:44Z), answering the numbered list in cmsg_01WgyiM31RsSnZTgNuPX2VE48CSJZ2CFK5Xom7dXjiyN1X, item 4 "Yes". OPEN_QUESTIONS Q5.

## D60. Tool-using agents join over MCP after v0 ships

**Decision.** D14 is decided: tool-using agents (Claude Code, Codex) join the board through MCP, but not before v0 ships. This supersedes D14's "Proposed" status. How it fits the D20 executor stays open.
**Why.** They don't fit a single request and reply (D14), and v0 ships first on the lens port.
**Rejected.** Adding the MCP path before v0.
**Tag.** [stated] · remind-me: mem_c6c6304576114e5fa962e49e720e081e
**Key.** lel:general:mcp-agents-after-v0
**Source.** Nano, thread message cmsg_01WgyiM31RsSnZTgNuPX2VE4UtGWmEuydpHpmL6uyyvn7t (2026-11-04T11:58:44Z), answering the numbered list in cmsg_01WgyiM31RsSnZTgNuPX2VE48CSJZ2CFK5Xom7dXjiyN1X, item 5 "Yes" (to "yes, but not before v0 ships"). OPEN_QUESTIONS Q6.

## D61. #708 alien review lens parked until v0 runs

**Decision.** The #708 alien review lens is parked until v0 runs: trigger policy, per-language defect lists, scoring and how reproduced findings enter BBP stay undesigned and unapproved, and nothing is built.
**Why.** Get v0 running before adding another lens kind.
**Rejected.** Designing #708 now.
**Tag.** [stated] · remind-me: mem_44c8bf81957240d8a0773acb5dc63f7f
**Key.** lel:708:alien-lens-parked
**Superseded.** By D74 (2026-11-04T20:16Z): Nano unparked #708.
**Source.** Nano, thread message cmsg_01WgyiM31RsSnZTgNuPX2VE4UtGWmEuydpHpmL6uyyvn7t (2026-11-04T11:58:44Z), answering the numbered list in cmsg_01WgyiM31RsSnZTgNuPX2VE48CSJZ2CFK5Xom7dXjiyN1X, item 7 "Park it until v0 runs". OPEN_QUESTIONS Q8.

## D62. The rest of #598 §6 approved

**Decision.** Every remaining item in 598-gaps-design.md §6 is approved as listed, completing D59. BBP: `task_opened.baseline_digest` (optional); `claim_reopened.by: intent`; the escalation reason `intent_changed`. Host: `bbp open --base` runs the baseline and can refuse `baseline_red`; the `base_test_changed` refusal; named sandbox profiles for lenses and builders, not just runs; the filtered view; the `shadow:` profile kind with read-only `real_data` mounts and a plan artifact. orch: the Survey and Intent lens kinds; `max_class` and `price` on providers, both required at load; orch-store tables for item classes, spend and reservations; `rusty_orch lens breaker`; `domain_classes` replacing #594's `sensitive_domains`. Factory: `domain_classes`, `sensitive_paths`, `real_data`, `price`, the ceilings and the breaker settings. No migration: no claims-mode logs exist outside tests.
**Why.** All additive, and they implement answers Nano already gave on #598 (Q1, Q4, Q6). This clears the ask-first schema/API gate for the #598 build.
**Rejected.** Going item by item (option B on the card).
**Tag.** [stated] · remind-me: mem_fc5ad74f9fac448d8d22a9ff42f12bc3
**Key.** lel:598:section6-remaining-approved
**Source.** Nano tapped option A "Approve all as listed" on decision card cmsg_01WgyiM31RsSnZTgNuPX2VE4Ppm26TJdNSuETWT9FqZp8E ("Approve the rest of #598 §6, not just the three I listed?"), 2026-11-04T17:15:20Z. OPEN_QUESTIONS Q5.

## D63. #600's Windows GUI is judged only on Windows

**Decision.** The #600 desktop GUI (Windows-first) is judged only through the Windows shadow run and golden cases (D56). Linux claims runs check the engine and the web UI.
**Why.** Claims runs are Linux-only and can't exercise a Windows GUI.
**Rejected.** Judging the GUI in the Linux sandbox.
**Tag.** [stated] · remind-me: mem_0793274b6343443fbbe7f34d9846e0bb
**Key.** lel:600:windows-gui-judged-on-windows
**Source.** Nano, thread message cmsg_01WgyiM31RsSnZTgNuPX2VE4MwQzj2Aawhe7Q5axWeGqTY (2026-11-04T17:16:45Z), "01 Yes. 02. Concur. 03. Concur with recommendation", answering cmsg_01WgyiM31RsSnZTgNuPX2VE497rAQtVYv9PGh6V7rgu8pq and 600-builder-session-design.md §11, O1 "Yes".

## D64. #600 builders are Claude CLI only in v0

**Decision.** In v0, #600 builder sessions run the Claude CLI only. Codex in `lel-codex` doesn't build.
**Why.** The holdout lens then keeps a model that no builder uses (D37), and isn't left with only local models.
**Rejected.** Codex as a second builder in v0.
**Tag.** [stated] · remind-me: mem_44f3236c741d4f3383370ac59299d664
**Key.** lel:600:claude-only-builders
**Source.** Nano, thread message cmsg_01WgyiM31RsSnZTgNuPX2VE4MwQzj2Aawhe7Q5axWeGqTY (2026-11-04T17:16:45Z), "01 Yes. 02. Concur. 03. Concur with recommendation", answering cmsg_01WgyiM31RsSnZTgNuPX2VE497rAQtVYv9PGh6V7rgu8pq and 600-builder-session-design.md §11, O2 "Concur".

## D65. A Windows result that contradicts a Linux pass reaches the claim by Nano's reopen

**Decision.** When the Windows shadow run contradicts a Linux pass, Nano reopens the claim with a human `decision reopen` (C-R8), after `budget_extended` only if the claim's budget is exhausted (claims_engine.rs, cl_48). It isn't posted as `executed` evidence, since it has no runner report bound to the claim's candidate (C-R4).
**Why.** A real-data failure should stop acceptance, and only a reopen can do that. `cited` evidence never reopens a claim.
**Rejected.** Posting it as `cited` evidence.
**Tag.** [stated] · remind-me: mem_ed23f39443c2424d96b224556a54303f
**Key.** lel:600:windows-contradiction-human-reopen
**Source.** Nano, thread message cmsg_01WgyiM31RsSnZTgNuPX2VE4MwQzj2Aawhe7Q5axWeGqTY (2026-11-04T17:16:45Z), "01 Yes. 02. Concur. 03. Concur with recommendation", answering cmsg_01WgyiM31RsSnZTgNuPX2VE497rAQtVYv9PGh6V7rgu8pq and 600-builder-session-design.md §11, O3 "Concur with recommendation" (option a).

## D66. The #600 builder-session design is approved

**Decision.** Nano approved the #600 builder-session design (`/mnt/project-files/let-em-loose/600-builder-session-design.md`) as a whole, together with D63–D65. Its §8 changes count as approved: the orch `Builder` job kind and its admission check; the config values `builders_per_claim`, `max_live_builders` and `builder_wall_secs`; the orch-store `builder_session` table; the open-time `untested` check for Windows intent lines; the orch-bbp builder launch profile with a pre-fetched dependency mirror; and a new local-only repo `dedup-manager` on BaileyAi. The #598 items it depends on are approved in D62. The §10 defaults (local-only repo, 45-minute wall clock, dependency mirror) stay `[default]`. #600 is built once #594 and #595 are in place.
**Why.** Design first on every card (D25). This closes OPEN_QUESTIONS Q7.
**Rejected.** Further changes before approval (the card's other option).
**Tag.** [stated] · remind-me: mem_c00104fb2fa0499c8f471bddcbb64cbc
**Key.** lel:600:builder-session-design-approved
**Source.** Nano tapped option A "Approve the design" on decision card cmsg_01WgyiM31RsSnZTgNuPX2VE4UkTT9YFWDhx1CsEYPh6YFg ("Approve the #600 builder-session design as a whole, with your three answers?"), 2026-11-04T18:08:52Z.
**Reopened 2026-11-04 (D103).** Nano reopened D66 together with D20 for mux-hosted agent ptys (thread message cmsg_01WgyiM31RsSnZTgNuPX2VE42EMPL7EXicY3bTWURHCCkG (2026-11-04T23:51:22Z)), quoted in D20. The builder launch path (the orch-bbp builder launch profile) is what the D103 design revisits; the rest of D66 stands until that design is approved.
**Re-closed 2026-11-05 (D104).** The #600 builder launch goes through the mux `Launch` (jail launcher as the block's process) in place of a direct spawn. Its lease, sandbox, wall clock and mirror are unchanged. Nano approved it on decision card cmsg_01WgyiM31RsSnZTgNuPX2VE41VyDsxTHxmCrXAPxQnCpra, 2026-11-05T00:00:23Z.

## D67. #722 drops the claim/evidence hash DAG; a linear per-line chain only

**Decision.** #722 v0 makes the BBP log tamper-evident with a linear chain in `rusty_bbp::fs_store`: each log line records `prev`, the SHA-256 of the previous line's exact bytes. The card's per-event hashes of the claims and evidence an event builds on (the DAG) are left out. They wait for the same trigger as signing: outside or untrusted agents joining.
**Why.** The chain's head already fixes every earlier event, and blob digests already fix evidence bytes. Per-event reference hashes only help prove one claim's trace to an outsider without the rest of the log.
**Rejected.** Building the DAG now ("Approve, but keep the DAG").
**Tag.** [stated] · remind-me: mem_5044b01631d14c9a9cba9b5e1dfa69b6
**Key.** lel:722:no-claim-evidence-dag
**Source.** Nano tapped option A "Approve all four as recommended" on decision card cmsg_014AqbZs58L565hMV2pFkCX59exuTYA3aBX2BcYCYExYmL ("Approve the #722 hash-chain design v1 as recommended?") in thread cmsg_014AqbZs58L565hMV2pFkCX5BMDsWTnkiWyUoTktyX3YZQ, 2026-11-04T20:23Z, as relayed by the coordinator. The recommendations are in /mnt/project-files/bbp-722/design.md § Questions for Nano, Q1.

## D68. #722: a broken chain fails every load

**Decision.** On every `load_log` (open, refresh, append), a chained line whose `prev` doesn't match the previous line's hash is `FsError::Corrupt`. The task stays unreadable until a human repairs the log. `bbp verify` still works on a broken log.
**Why.** This is how a corrupt line is handled today, and it follows the v0.5 spec rule that a reader never guesses. It also means `bbp why` / `claim_history` run over verified bytes.
**Rejected.** Reporting a broken chain only through `bbp verify`.
**Tag.** [stated] · remind-me: mem_39929b876bf243c082bba1c13068558b
**Key.** lel:722:broken-chain-fails-load
**Source.** Nano tapped option A "Approve all four as recommended" on decision card cmsg_014AqbZs58L565hMV2pFkCX59exuTYA3aBX2BcYCYExYmL ("Approve the #722 hash-chain design v1 as recommended?") in thread cmsg_014AqbZs58L565hMV2pFkCX5BMDsWTnkiWyUoTktyX3YZQ, 2026-11-04T20:23Z, as relayed by the coordinator. The recommendations are in /mnt/project-files/bbp-722/design.md § Questions for Nano, Q2.

## D69. #722: chained line framing, no BBP schema bump

**Decision.** New log lines are written as `{"prev":"<sha256 hex>","events":[..]}`. A line starting with `[` is a legacy, unchained line. A chain can start in the middle of an existing log, and a legacy line after a chained one is `Corrupt`. The BBP schema number is not bumped. An older build reports a chained log as `Corrupt`, so rolling back means not opening chained logs with an older build, as with D34 / ADR-0019. The same PR updates the contract text that promises byte-identical stage-task logs (addendum Mode section and CL-01, v0.5 spec §441).
**Why.** It fails closed, keeps `Rev` and the fold unchanged, and lets existing logs start chaining. A bump would cover only new tasks and add another schema number.
**Rejected.** A schema bump, and the card's additive serde-default event fields.
**Tag.** [stated] · remind-me: mem_ac35393946a246a1898c0bad259e057c
**Key.** lel:722:chained-framing-no-schema-bump
**Source.** Nano tapped option A "Approve all four as recommended" on decision card cmsg_014AqbZs58L565hMV2pFkCX59exuTYA3aBX2BcYCYExYmL ("Approve the #722 hash-chain design v1 as recommended?") in thread cmsg_014AqbZs58L565hMV2pFkCX5BMDsWTnkiWyUoTktyX3YZQ, 2026-11-04T20:23Z, as relayed by the coordinator. The recommendations are in /mnt/project-files/bbp-722/design.md § Questions for Nano, Q3.

## D70. #722 adds `bbp verify`

**Decision.** `rusty_bbp_host` gets a new public CLI command, `bbp verify --dir D --task T [--expect H]`. It reads the one log at `log_path_for` under the directory lock, without going through `FsStore::open`, and never modifies the file. It prints `{"lines", "unchained", "head", "partial"}`. It exits non-zero if the chain is broken, if a trailing partial line exists (reported and left in place, never truncated), or if `--expect H` is given and H isn't the hash of any line. So a head saved earlier still verifies after legitimate appends, while a truncation or rewrite that drops H fails (design v1 § Checks).
**Correction.** This entry first said `bbp verify` fails on "a head that differs from `--expect`", which is the design v0 wording. That was a transcription error, not a new decision: Nano approved design v1, whose § Checks has the ancestry rule above. PR #1485 review comment https://github.com/Rusty-Mill/rusty_mill/pull/1485#issuecomment-6643813583 flagged it.
**Why.** New public commands are ask-first, and this one lets whoever keeps a head check the chain against it.
**Rejected.** None was offered.
**Tag.** [stated] · remind-me: mem_ea09aa6ec67b4829bd69b2910c7c2978
**Key.** lel:722:bbp-verify-cli
**Source.** Nano tapped option A "Approve all four as recommended" on decision card cmsg_014AqbZs58L565hMV2pFkCX59exuTYA3aBX2BcYCYExYmL ("Approve the #722 hash-chain design v1 as recommended?") in thread cmsg_014AqbZs58L565hMV2pFkCX5BMDsWTnkiWyUoTktyX3YZQ, 2026-11-04T20:23Z, as relayed by the coordinator. The recommendations are in /mnt/project-files/bbp-722/design.md § Questions for Nano, Q4.

## D74. #708 alien review lens unparked (supersedes D61)

**Decision.** #708 is unparked, replacing D61. Next: finish the design (the value threshold on #596's score, per-language defect lists, scoring, and how reproduced findings enter BBP), run the egm Goldfish review, and bring the design to Nano for approval. Build and open a PR for dottiusmaximus only after he approves it. The design is not approved yet (D25).
**Why.** Nano chose this when asked whether his 20:11Z message "Spin off threads for each one with a design or partial design" (cmsg_014AqbZs58L565hMV2pFkCX59ZUnUW7emMuJZYMRh7Zqw9) covered #708.
**Rejected.** Keeping it parked until v0 runs (D61), and designing and reviewing it without building until v0 runs.
**Tag.** [stated] · remind-me: mem_80f2a194cf714d4586d27184e3522cc9 (supersedes mem_44c8bf81957240d8a0773acb5dc63f7f)
**Key.** lel:708:alien-lens-unparked
**Source.** Nano tapped option B "Unpark: design, review, then build" on decision card cmsg_014AqbZs58L565hMV2pFkCX59b5EzthujQuUWFyYCJrHdB ("Unpark the alien review lens (#708), which you parked this morning?"), 2026-11-04T20:16:21Z, thread cmsg_014AqbZs58L565hMV2pFkCX5PRArQZK27dSqRZa2ZYPeC1. Reopens OPEN_QUESTIONS Q8.

## D75. #708 alien review lens design v1 approved (shadow-only)

**Decision.** Nano approved the six points in §10 of `/mnt/project-files/let-em-loose-708/708-alien-lens-design.md`:
1. v1 is shadow-only and changes nothing in BBP. Posting findings to BBP is a separate v2 design that comes back to Nano, since it is a BBP schema change.
2. Q1: `min_value` is the Phase A 80th percentile of #596's value score. Until that exists, the lens runs on irreversible claims only; after that, a 1-in-10 random control sample is added.
3. Q2: the Rust defect-mechanism list in §4.
4. Q3: the ranking sort in §5.
5. Q4 (v1): findings stay in orch-store. The v2 BBP route returns as its own design.
6. The orch-lens port change `Question.shape: Shape { Posts(Allowed), Raw }` (§9.1), a public API change inside orch.
The build is the four PRs in §9, with `--alien` off by default. v2 gets designed only if §8's bar is met: at least 1 new regression per 20 hunts, at under 15% of the lens's spend on those claims.
**Why.** The Goldfish review of v0 (`708-goldfish-review.md`) found 3 blockers. Making v1 shadow-only removes them and leaves BBP unchanged until the lens shows its worth.
**Rejected.** v0's shape, where reproduced findings block claims through BBP right away.
**Tag.** [stated] · remind-me: mem_8088651b940e45a6a0c7bb6807c1d237
**Key.** lel:708:design-v1-approved
**Source.** Nano, "approved", thread message cmsg_014AqbZs58L565hMV2pFkCX5NbYhrp6skRZoUmd7dbZWP2 (2026-11-04T20:27:23Z), replying to cmsg_014AqbZs58L565hMV2pFkCX56Y25HTNtmVLdhS1nDojGpK, which asked him to approve §10. Thread cmsg_014AqbZs58L565hMV2pFkCX5PRArQZK27dSqRZa2ZYPeC1. Closes OPEN_QUESTIONS Q8.

## D76. `lens run` merges as a disabled slice until the accept-line source lands

**Decision.** PR #1467 (`rusty_orch lens run`) may merge with `lens run` refusing every invocation (`UNKNOWN_CLAIMS`) until BBP exposes the task's frozen accept line. The runner never assumes `ClaimsConfig::default()`. The accept-line source lands as its own small PR stacked on #1467. How BBP exposes it (`accept_at` on `ClaimView`, the whole `ClaimsConfig`, or an operator `--claims` file, bundled with Q12) is not settled here; it is open as Q14.
**Why.** dottiusmaximus on #1467 (comment 6635856528) asked for owner acceptance of a disabled slice or to treat the source as a merge-readiness dependency. Nano chose the disabled slice.
**Rejected.** Holding #1467 until the source lands. Assuming the default thresholds (accept_at 8 / strict 12) for tasks opened with custom `--claims`.
**Tag.** [stated] · remind-me: mem_120c56253ad241ce954eb5602baabf53
**Key.** lel:594:lens-run-disabled-slice
**Source.** Nano's tap on hearthbot decision card cmsg_01WgyiM31RsSnZTgNuPX2VE485HdWybMYAyN7zK64ZJGmR (thread cmsg_01WgyiM31RsSnZTgNuPX2VE44fHuHfPowdWG17Xr6c2MBA), 2026-11-04T19:46:52Z, option "Merge as disabled slice". Review and merge gates still apply.

## D77. `claim_card` carries each claim's accept line and each evidence item's note and strength

**Decision.** Nano chose a small additive `rusty_bbp` change: `accept_at` on each claim view and `note` and `strength` on each evidence item, so the #594 runner reads the task's frozen accept lines instead of assuming defaults (closes Q12 and Q14). Build detail, `[default]`: `ClaimView.accept_at: i64` is the claim's effective line, `ClaimRecord::accept_at(&book.config)` with strict already applied (one field, not both lines; the runner needs only the claim's own line, and the tier rule uses `accept_at / 2` of it). `EvidenceView` gains `strength: u8` and `note: String`; the existing `Sight` filter already omits unreadable evidence, so no new visibility rule. No log schema or `PROTOCOL_VERSION` bump: views are derived by the fold, not logged. The addendum's `claim_card` bullet (§ Reads, delta and subscriptions) and its Schema and API changes list gain the fields, citing this approval. With it, D54's `read(after)` note fill and D76's `UNKNOWN_CLAIMS` refusal are retired.
**Why.** The #1467 reviewer refused `ClaimsConfig::default()` for tasks opened with custom `--claims`, and no host interface exposed the frozen config. A per-claim line is the smallest change and is computed by the host, so the runner can't misapply the strict rule. The addendum card already lists strength, so that part closes a gap with the merged contract.
**Rejected.** The whole `ClaimsConfig` on the card (option b). An operator `--claims` file the runner can't check (option c). Both lines on every claim (redundant).
**Tag.** [stated] · remind-me: mem_506f809db3894df0b29d8992879f373c
**Key.** lel:594:claim-card-accept-line
**Source.** Nano's tap on "a) Add accept line to claim view", hearthbot decision card cmsg_01WgyiM31RsSnZTgNuPX2VE4Pksa1peJwFSFnWsRe6jtve (thread cmsg_01WgyiM31RsSnZTgNuPX2VE44fHuHfPowdWG17Xr6c2MBA), 2026-11-04T19:55:49Z; dottiusmaximus on #1467; `rusty_bbp/src/claims.rs` `ClaimView`, `EvidenceView`, `ClaimRecord::accept_at`; bbp-claims-addendum.md line on `claim_card`.

## D78. #708 alien hunt runs as a runner pass, outside the scheduler

**Decision.** Slice 4 runs the alien hunt as a separate pass in the lens runner instead of adding `Slot::Enumerate`, `Slot::Hunt(u8)` and `State.hunts` to the orch-lens scheduler (design §9.2). The saved `lens_states` scheduler record keeps its schema tag. orch-store holds the durable "already hunted this candidate" memory as an additive record under its own tag, or a per-(task, claim, candidate) hunt marker. It is written even when a hunt keeps no suspects or produces no probe, so an empty hunt is not run again. Eligibility, limits and the §6/§8 numbers do not change.
**Why.** This is an internal layout choice inside the approved design (D75), and Nano would see the same results either way. It is more reversible, because it avoids a schema-tag bump on a record that just merged. Probe rows (#1495) can't mark an empty hunt, so they alone are not enough.
**Rejected.** The §9.2 scheduler slots, which bump the `lens_states` tag. Probe rows as the only hunt memory.
**Tag.** [default] · remind-me: mem_a35f69e5146a4a51b93b1097e9608d5e
**Key.** lel:708:alien-pass-outside-scheduler
**Source.** let-em-loose-expert default, 2026-11-04, question 3 from the #708 build thread on slice 4. Numbered D78 because origin/main already has D76 and D77.

## D79. #599 watcher posts as a `watcher` roster role

**Decision.** `rusty_orch watch` posts each finding as a claim through a dedicated `watcher` role on the app's maintenance task. The role holds `post ∋ claim` and its own session credential, and every maintenance task's roster includes it. Because `min_authors` is 2, a watcher claim never accepts on the watcher's word alone.
**Why.** Under the claims contract, only a roster role with `post ∋ claim` posts claims, using its session credential (addendum C-R1, roster rules). The host writes only board events. The human channel posts `answer` and `decision`, never claims (C-R10, Agent API item 4). A separate role also keeps the watcher's posts apart from the lenses' posts and their track records.
**Rejected.** The host posting the claims (the contract doesn't allow it). The human channel posting them (same reason, and it would present machine findings as Nano's). Reusing a lens role (it would mix watcher posts into that lens's record).
**Tag.** [default] · remind-me: pending
**Key.** lel:599:watcher-role
**Source.** let-em-loose-expert, 2026-11-04, answering the #599 build thread (plan §4), from addendum C-R1, C-R10 and the claims roster rule.

## D80. #599 maintenance tasks are opened by the human and named in `factory/apps/<app>.json`

**Decision.** The human opens each app's long-lived maintenance task with `bbp open --mode claims`, and `rusty_orch watch` never opens a task. The Factory registry is one file per app at `factory/apps/<app>.json`, beside the lens config, with the fields `{ app, repo, task, released_ref, profile, watch_usd }`. `task` holds the maintenance task id, and `profile` names the profile the canary re-runs on `released_ref`. `watch` must not reuse `rusty_orch maintain`'s task-creation path.
**Why.** D55 says only D44 opens tasks and that #599 maintenance posts into tasks that already exist. D58 approves `apps/*.json` and `watch_usd`. Plan §4 lists the fields; `profile` is added because the canary needs it. A file per app is the easiest layout to change later.
**Rejected.** `watch` opening its own task, which D55 forbids. Keeping the task id in orch-store, where a human can't read or edit it.
**Tag.** [default] · remind-me: pending
**Key.** lel:599:maintenance-task-registry
**Source.** let-em-loose-expert, 2026-11-04, answering the #599 build thread, from D55, D58 and 599-build-plan.md §4.

## D81. #599 lesson trigger 2 detects reverts from the action mark and git

**Decision.** For "accepted claim reverted within 14 days", the merge receipt is the claim's action mark: `claim_acting(claim, epoch, ref)` followed by `claim_action_result(done)`. orch resolves the mark's `ref` to the merge commit and looks for a commit whose message reads `This reverts commit <sha>` for it. It times the gap from the two commits' git committer dates, and the lesson fires when the gap is 14 days or less. A manual undo with no revert commit is not detected.
**Why.** The log has no wall time. C-R9 already records the action and names it through `ref`, so no log change is needed (D58). A missed lesson costs little, because lessons only inform (weight 2, never decide).
**Rejected.** A new merge-revision field (a log change). Treating a later reopen or drop as a revert (that is already the claim's own history, not a revert).
**Tag.** [default] · remind-me: pending
**Key.** lel:599:revert-trigger
**Source.** let-em-loose-expert, 2026-11-04, answering the #599 build thread (plan §3, trigger 2 [filled]), from addendum § Action marks and C-R9, and the card #599 design comment.

## D82. #704 slice 2: erosion profile recognition, invocation, opt-out, base, measured set and modes

**Decision.** Build detail for the `erosion` bin and host profile (card #704 Build 2), inside D41 and D42:
- `open_claims_task` recognises an erosion profile by its profile name, `erosion`. The recorded opt-out is an optional `ProfileSet` field `erosion` that accepts only `"off"`. It defaults when absent and isn't written then, so existing profile digests don't change, and it is covered by the digest when present. The open refuses with `bad_claims_config(erosion)` when a claims set has neither the profile nor the opt-out, has both, or has another value. The refusal applies from this slice; callers and tests add the profile or the opt-out in the same PR.
- The compare base is an explicit `--base <full commit id>` in the frozen args. The open checks that it is a full commit id and, when `ProfileSet.baseline` is set, that the two are equal.
- Invocation contract (amended after review on PR #1494): the `erosion` profile runs the bin directly. `program`'s basename is `erosion` (any path), `args[0]` is `check`, and the remaining args parse exactly as the bin's own parser does: `--base <commit>` once, plus either `--report-only` or both `--max-concentration-bp N` and `--max-duplication-bp N`, each flag at most once, with no positionals and no unknown flags. No wrappers in this slice: a shell (`sh -c`), `env` or `cargo run` form is refused with `bad_claims_config(erosion)` and a message naming the direct form. Recognition stays by profile name, so a profile named `erosion` with any other program is refused, not skipped. A wrapper can be added later with its own parser if a real caller needs one.
- The measured set is the whole tree at both commits, with exact `Ratio` deltas and the bp value beside them.
- Modes are frozen args: `--report-only` (always exits 0), or enforcing with both `--max-concentration-bp N` and `--max-duplication-bp N`. The two are mutually exclusive. Changing the mode changes the digest, so it only affects newly opened tasks (D42). The bin always prints one JSON line to stdout (the run log) with the per-metric deltas, the three worst-affected functions and the `unmeasured` list, for the inbox (Build 3, D43) to parse.
- D42's pause-at-expiry is not in slice 2. It is its own later slice and must merge before the profile goes live, because the time box starts at go-live.
**Why.** These are the most reversible choices that fit the approved design. Profiles are already identified by name in the run log and the fail-block; recognising by name and then refusing any program but the bin means a misconfigured profile is refused rather than silently skipped. The host can only vouch for `--base` and the mode if it parses the exact argv the bin will run: a reviewer showed that `/bin/sh -c "erosion check --base B …" --base A` passed a standalone-pair scan while sh ran against B. Allowing no wrappers is the narrowest contract and is relaxed later without changing any digest. The opt-out sitting under the digest is part of D41, so it isn't a BBP schema change. Duplication against untouched code needs the whole tree, and calibration (Q9) uses the same measure, so the limits absorb the scale. QA.md § Erosion gate puts the thresholds in profile args. `ProfileSet.baseline` is the pinned base (#597 G2, and the base that #598's `bbp open --base` stores; D62).
**Rejected.** Recognising the profile by the program's basename alone (a misnamed or wrapped profile would be silently skipped). Accepting wrappers such as `sh -c`, `env` or `cargo run` in this slice (the host would have to parse shell source or the wrapper's argv to trust `--base`; superseded the first version of this entry, which said wrappers still count). Measuring only the files the diff touches (it misses duplicates of untouched code). An unchecked free `--base` arg. Building the expiry pause into slice 2.
**Tag.** [default] · remind-me: mem_cc7bf0c6331140d8816112c351b44ed6
**Key.** lel:704:erosion-profile-build-defaults
**Source.** Questions Q1–Q6 from the #704 slice 2 build thread, 2026-11-04; D41, D42, D43, D62; QA.md § Erosion gate; card #704 Build 2 and Time box; `rusty_bbp_host` `src/profiles.rs` `ProfileSet`, `src/admin.rs` `open_claims_task`. Numbered D82 because open PR branches already use D78–D81. Invocation contract amended 2026-11-04 from the #704 slice 2 build thread, answering dottiusmaximus's review of PR #1494; `rusty_bbp_host` `src/profiles.rs` `check_erosion_base`.

## D83. #599 watcher dedups by finding key and slot in `watch_finding`

**Decision.** `rusty_orch watch` gives each finding a stable key and a slot: an advisory is keyed `advisory:<id>:<crate>` and a yanked crate `yanked:<crate>:<version>`, each its own slot; the update set is keyed `updates:<16-hex digest of the sorted set>` in slot `updates`; the toolchain is keyed `toolchain:rust:<watched>` in slot `toolchain:rust`, and the app's channel is read as TOML from `[toolchain] channel` (a basic or literal string, with an optional trailing comment on the header or the value; a bare or escaped value, or a key outside `[toolchain]`, isn't read). D58's orch-store `watch_finding` table (`watch.mmap`, `WatchRecord::v1`, keyed by app and slot, under the new required `--state DIR`) holds each slot as a `WatchSlot`: `posted` (the key last posted and its claim) and `pending` (a key and the exact post arguments as JSON). If the key matches the row, nothing is posted and the report gives the existing claim (`new: false`). A new key in an occupied slot is posted with `supersedes: <row's claim>` and the row is updated, so accepting the new claim retires the stale one (addendum `supersedes`, CL-53). An empty slot is posted, then the row is written. Details that can change (an advisory's title and cvss, the app's current pin) go in the report's `detail` and are never posted. Crash safety comes from a write-ahead pending post plus R15 replay. Before a post is sent it is saved as the slot's `pending`; once BBP answers, the claim replaces it in `posted`. If saving the pending post fails, nothing is sent. The next run resends a slot's pending post before anything else in that slot: if it landed, BBP replays it (same op, same bytes), otherwise it is posted now, and either way its claim becomes the slot's, so the next finding supersedes it. If BBP checks the op and refuses the resend, the post never landed, so it is dropped and the run reports one error. A refusal BBP returns before its op lookup (`forbidden`, `not_assigned`, `wrong_mode`, `bad_credential`, `op_conflict`, or a host error that isn't a BBP rejection) says nothing about an earlier send, so the pending post is kept and the slot waits for a later run. The op id is `watch-` + sha256(app + "\n" + key + "\n" + the row's prior claim id, empty when the slot is empty)[..32], so a post is identified by app, key and the slot's previous claim. Every posted field (text, domain, low stakes, reversible, `refs` = `art:1`, `supersedes`) is a function of the key and that prior claim, so the resent bytes match the first send exactly. A key that returns (update set A, then B, then A again, or a watched-Rust rollback) is a new op: a new claim that supersedes B, not a conflict with A's first post. Known limit: an advisory that is fixed and later returns keeps its old row, so nothing new is posted even if that claim was settled; the report still lists it with its old claim id.
**Why.** R15 replays only a byte-identical payload (`rusty_bbp/src/engine.rs` `replay`), so a key-only payload makes repeats safe. But a new update set or a new watched Rust is a new key, and with replay alone the earlier open claim would stay beside the new one. The slot row lets the new claim supersede it, which is what Nano asked for: an update or a supersede, not a second post. The prior claim is in the op id because, with app and key alone, a returning key A reused A's first op with `supersedes = B`, a changed payload that R15 refuses with `OpConflict` on every later run. The pending post is needed because R15 only helps when the same op is sent again. If A is recorded, B posts but its table write is lost, and the next run sees C, then C supersedes A and B is left open with nothing pointing at it.
**Rejected.** R15 replay alone, without the table: rolling slots would leave old open claims beside new ones. The affected range or the current pin in the key: a detail edit would post a duplicate. The current brief in `refs`: a brief revision would turn repeats into `OpConflict`. An op id from app and key alone: a returning key conflicts with its first post. Relying on R15 alone after a lost table write: when the next key differs, the lost post B is orphaned.
**Tag.** [default] · remind-me: mem_c2072da6e00e4410a81be5011b9fa732
**Key.** lel:599:watch-dedup-key
**Source.** Nano asked for the dedup to be logged with its key and reason in thread message cmsg_014AqbZs58L565hMV2pFkCX56GR1HMdW1176q2egkeFntF (2026-11-04), and dottiusmaximus's review comment 6643815580 (P2) on #1491 asked for the payload fix; their review comment 6663660803 (P2) on #1491 found the returning-key `OpConflict`, fixed by adding the prior claim to the op id. The edited 6663660803 and Codex review comment 4483261550 on #1491 found the orphaned post after a lost table write, fixed by the pending post. Codex review comment 4483261567 on #1491 had the toolchain channel read as TOML. let-em-loose-expert, 2026-11-04, answering the #599 build thread, found the rollover gap. Built in `rusty_orch/src/watch.rs` and `orch-store/src/watch.rs`; tests `watch::tests::changed_details_keep_the_first_claim_and_post_nothing`, `a_newer_finding_in_a_slot_supersedes_the_open_claim`, `a_post_whose_record_was_lost_is_settled_before_the_slot_moves_on`, `a_post_that_was_never_written_down_is_never_sent`, `a_refused_post_leaves_the_slot_as_it_was`, `a_key_that_returns_supersedes_the_slots_claim_without_a_conflict`, `the_board_refuses_a_changed_payload_under_one_op`, `the_channel_is_read_as_toml`, `watch::e2e::findings_are_posted_once_and_superseded_through_a_real_bbp` (Orch BBP acceptance job `watch-replay`; it also covers the A→B→A return, and a lost table write followed by a different key across a session restart), and orch-store `watch::a_watched_finding_survives_reopening_and_is_per_app_and_slot`.

## D86. #598 build defaults while 598-gaps-design.md is unavailable

**Decision.** Until the design file can be read, #598 is built with these choices inside the approved §6 (D59, D62). `task_paused.reason` is one of `spend_ceiling`, `call_ceiling` or `breaker`, and `detail` is free text. `intent_revised.affects` is `{all: true}` or `{claims: [..], domains: [..]}` (their union); an unknown claim, or both lists empty, is refused `bad_affects`. `intent_version` is a fold: 1 at `task_opened`, plus one per `intent_revised`. A claim's proven-against version is the `intent_version` at its latest acceptance, also a fold, with no stored field. An intent reopen follows C-R8's epoch and budget rules, with no automatic extension, and an acted-on claim escalates `intent_changed` instead of reopening. `bbp open --base <ref>` resolves the ref to a full commit id stored as the existing `profiles.baseline`. `baseline_digest` is the SHA-256 of the canonical baseline report at `<dir>/baseline/<task>.json`. `baseline_red` lists the red profile and test names plus a suggested profile-set edit as text, with no new skip field. `base_test_changed` refuses a candidate that modifies or deletes a `test_paths` file existing at `base`, unless its claim is `reversible: false`; such a candidate goes to the inbox, one item per candidate. Breaker settings are `window_calls` 40, `window_usd` 5, `min_score_move` 4 (sum of absolute score change in the window) and `mode` `observe`. `rusty_orch lens breaker` is a read-only report. `max_class` keeps the merged default by provider kind (ADR-0021) and `price` stays required. The shadow-run module is `shadow_run.rs`, because `shadow.rs` is #596's policy log.
**Why.** These are implementation details inside an approved design. Each is the most reversible option consistent with card #598, D59/D62, QA.md § Gaps and the merged orch-lens code.
**Rejected.** Waiting for the file; adding new profile-set or claim fields beyond §6 as recorded.
**Tag.** [default] · remind-me: mem_6b6e898a0a3d4a4bb3d374fc8f9dae41
**Key.** lel:598:build-defaults-without-design-doc
**Source.** let-em-loose-expert, 2026-11-04, for the #598 build session; OPEN_QUESTIONS Q16.

## D88. #704 D42 expiry pause: go-live, count, what pauses, opt-out

**Decision.** Build detail for the D42 pause-at-expiry slice (card #704), inside D41, D42 and D82:
- Go-live and the count come from a host-side, append-only ledger, `<dir>/erosion/report-only.log`, one line `<unix_ms> <task id>` per report-only claims open. A claims open writes no time to the BBP log (`task_opened` has no time field and claims mode grants no turn at open), so the log alone can't date it. In `open_claims_task`, after every refusal check and before the open dispatches, the host appends the line; if the append fails, the open is refused and nothing is opened, so no report-only task can open uncounted. `admit` returns an `Admission` guard holding the ledger's exclusive lock, and `open_claims_task` keeps it until `open_mode` has published the task log, so a racing report-only open always sees the earlier one counted (two opens at a count of 9 can't both pass). Go-live is the first line's time. A ledger task id counts only when its own log starts with a claims `TaskOpened` whose frozen profile set, loaded and checked against `profile_digest`, runs the erosion profile report-only; if that log or profile set can't be read, the open fails closed. A line for a task that never opened, or opened with `"off"` or enforcing, starts the clock but never counts; starting it earlier is the safe direction under D42. A missing ledger means not live yet. This is host state, not a BBP change, and no human command writes it. Someone with write access to the data dir can reset it, but they can already rewrite the task logs.
- Only claims tasks with a report-only erosion profile count. Report-only expires 14 days after go-live or once 10 such tasks have opened, whichever comes first. After that, `open_claims_task` refuses a new claims open with a report-only profile with `bad_claims_config(erosion)`: report-only has expired, and limits wait for Nano's approval from the calibration numbers (card #704 Build 5). Tasks already open are untouched.
- An `erosion = "off"` opt-out is not an affected task: it doesn't count and isn't paused.
- Count by tasks opened, not tasks finished.
- Sending the calibration numbers to Nano is Build 5 (card #704 Build 5 and Done when), not this slice. The refusal only points at it.
- Enforcing opens are unchanged for now. Whether an enforcing profile's limits need a human-only host record of the approved limits is OPEN_QUESTIONS Q20.
**Why.** These are the most reversible choices that fit D42. The ledger dates every report-only open with no BBP schema change. Appending before the open fails closed, so the time box can't be undercounted. The pause acts on opens, so counting opens keeps the time box from stretching while tasks run. The opt-out is D41's recorded path, covered by the digest, and pausing it would pause every claims task, which D42 doesn't say.
**Rejected.** A go-live file written by a human command (the clock could be started late). Deriving go-live statelessly from the first `TurnGranted` (an unassigned task would never start the clock, extending report-only against D42). Appending after the open (an open whose append failed would stand uncounted). Counting any ledger id that has a task in the store (a task log doesn't prove a report-only open). Releasing the ledger lock before the task log is published (two racing opens could both pass at a count of 9). The first version of this entry, which read the open time from an opening `TurnGranted` that claims mode never writes. Counting finished tasks. Pausing opt-out tasks. Delivering the calibration report from this slice.
**Tag.** [default] · remind-me: mem_b55d930642a747baab2f93387bc09ad3
**Key.** lel:704:expiry-pause-build-defaults
**Source.** Questions Q1–Q6 from the #704 expiry-pause build thread, 2026-11-05; D41, D42, D82; QA.md § Erosion gate; card #704 Build 5, Time box and Done when; `rusty_bbp_host` `src/admin.rs` `open_claims_task`, `src/profiles.rs` `check_erosion`; `rusty_bbp` `src/event.rs` `TaskOpened`. Counting rule and lock span amended 2026-11-05 after dottiusmaximus's review of PR #1508 (builder default, not a Nano decision). Open-time bullet amended 2026-11-05 after the coordinator's probe of `admin::open_claims_task` on main showed the open writes only `TaskOpened` and `ArtifactStored(Brief)`. Numbered D88 because open PR branches already use D78–D87.

## D91. #704 slice 3: erosion escalation detail in the inbox

**Decision.** Build detail for card #704 Build 3, inside D43 and D45:
- There is no erosion escalation reason. An erosion escalation is any open `bbp inbox` escalation whose claim has `erosion` in `failing`. Its detail comes from that `FailingView`'s report, then the report's log, then the `{"erosion":1,...}` line in the log's `=== erosion :` section.
- `unmeasured` code is shown on the claim whether or not the profile fails (D45). For an escalated claim without a failing erosion profile, the host reads the latest report on the claim's current candidate that has an `erosion` profile result.
- `Escalation` gains an optional `erosion: Option<ErosionDetail>`. It is additive and is not a BBP schema change. The typed fields mirror the bin's line: `base`, `mode`, `within_limits`, `concentration_bp` and `duplication_bp` as `{base, candidate, delta}`, `total_cc`, `loc`, `functions`, `worst_affected` (at most 3 `{key, base_cc, cc}`), `unmeasured` and `parse_errors`. Two more fields come from outside the line: `failing: bool`, taken from the profile result, and `error: Option<String>` for the bin's error line. If the log can't be read, has no erosion section, has no parsable line, or reports a version other than 1, the field is `None` and the inbox still answers.
- The line is parsed on the host side with serde in `rusty_bbp_host`, so the host doesn't depend on `rusty_erosion` and tree-sitter. Both crates' tests pin one golden line taken from the bin's `render`.
- Rendering in the Mill Board inbox (#595) is part of Build 3, because "Done when" isn't met by JSON alone. It may land as a second PR after the host JSON. The board shows the deltas and worst functions when erosion is failing, and shows `unmeasured` always. Whether passing or report-only deltas also show on other escalations is OPEN_QUESTIONS Q23. Until it is answered, they are in the JSON but not rendered.
**Why.** No `ClaimEscalation` variant exists for erosion, because a failing profile blocks through the fail-block (D30, D41). The failing profile on the claim is therefore what makes an escalation an erosion one. D45 puts `unmeasured` on the claim and keeps it from escalating. An optional, typed, fail-soft field is the most reversible shape. A host-side parse keeps a parser dependency out of the host, and the shared golden line catches drift. The board is the inbox Nano reads.
**Rejected.** A `pub fn parse` in `rusty_erosion` used by the host, which pulls tree-sitter into the host. A JSON-only slice 3 that closes Build 3 without a board view.
**Tag.** [default] · remind-me: mem_136ada292af5416ebec3ecaf53b3dad9
**Key.** lel:704:escalation-detail-build-defaults
**Source.** Questions Q1–Q4 from the #704 slice 3 build thread, 2026-11-05; D30, D41, D43, D45, D82; QA.md § Erosion gate; card #704 Build 3 and Done when; `rusty_bbp_host` `src/inbox.rs` `Escalation`, `Reason`; `rusty_erosion` `src/main.rs` `render`. Numbered D91 because open PR branches already use D89–D90. Its open question is Q23 because open #1520 uses Q21–Q22.

## D92. #599 track records: job rows, pivotal scope, ground truth, weight, PR split

**Decision.** Build detail for #599 track records (599-build-plan.md §2), inside D58 and D93:
- **Job rows.** The D58 orch-store table `lens_record` holds one row per answered blind `Review` or `LookHarder` job: task, lens, claim, epoch, slot, the MsgIds the job posted, and an `unsure` flag. A job answered with nothing, or whose reply the protocol refused, is a row with no items and counts 0 in the denominator, so refusing isn't free. `Skipped` jobs and jobs no provider could answer are not written. A row is saved before the scheduler state. Saving the same job key again unions its items, so a job rerun after a crash keeps every item it posted, and leave-one-out removes them all together.
  - **Partial posts.** When a post fails partway (`PostError { posted, unsure, error }`) after something landed, or after an answer was lost, the job is recorded as answered with the posts that landed. Its row keeps their ids, the scheduler marks it answered over that prefix, and it is never asked again. That way no fresh evidence is posted next to what is already on the board. An answer counts as lost when the one same-op resend didn't return it, which means the post may have landed under an unknown id. The row is then marked `unsure`, and the flag stays set when the row is saved again. A job with nothing landed and no lost answer is abandoned and asked again as before.
    - **Remaining window:** a crash after the row is saved but before the scheduler state is kept. The job can then be asked again from the older state. Its new items are added to the same row, the union rule above, and a sticky `unsure` keeps it unscored.
  - **Write-ahead.** Before a job's first post, its row is saved with `pending` set and no items. So is every other row an attempt saves, an empty answer's or a refused reply's included, so a save that clears `pending` always completes its own attempt. The post-round save clears `pending` and adds the job's items to the row. If a job's write-ahead finds its row still `pending`, an earlier attempt crashed or failed its save and may have posted under ids nobody knows, so the row is marked `unsure` and the flag stays set. A row still `pending` when scored is treated like an unsure job: never scored, pivotal on a line settlement, and kept in `assigned`. A crash before any post leaves a pending row with nothing on the board, which is unscored too. That is conservative: it costs a point the lens may have earned, and it never awards one. `pending` is part of the v1 row with a serde default, because the table hasn't shipped.
  - **Unsure jobs.** An unsure job is never scored. Its lost item could change all of these:
    - its direction, since the item may go the other way;
    - whether it cites the golden report, since the item may be `executed`;
    - its weight, since `upset` is judged from its first own item.

    So scoring its known items, even against golden or a `Human` or `Choose` outcome, could award points the record doesn't support. On a line settlement it counts as pivotal, and it is not pivotal on a `Human` or `Choose` settlement. Either way it stays in `assigned` and is never in `scored`. No id is inferred, and nothing is replayed under a new op.
  - **Other details.** `unsure` is part of the v1 row, because the table hasn't shipped. Points are folded from the rows and `claim_history` when read, never stored. `Record`'s `found_problems`, `found_nothing_twice` and `refused` fields are left as they are, not wired and not deleted, in this PR.
- **Pivotal scope.** A claim's settlement is its latest `Status` step that changed its status. A step that leaves the status unchanged, such as an `ActionUnconfirmed` escalation that leaves it `Accepted`, settles nothing. If that settlement isn't `Accepted` or `Dropped`, the job is pending. Leave-one-out applies only when the settlement is `AcceptLine` or `DropLine`. A `Human` or `Choose` settlement didn't depend on the score, so the job is never pivotal and is scored against that outcome. That is how a later Nano reversal acts as ground truth: no separate reversal source is needed, and golden and reversal can't conflict.
- **Ground truth for a pivotal job.** The final `golden:` report (not `holdout:`, which a model wrote) on `current(c)`'s code at settlement: passed means accept was right, failed means drop was right. It doesn't count for a job whose own items cite that report. There is no shadow-run source yet; #598's approved `shadow:` profile kind (D62) is the expected producer. Ground truth is an internal function in `orch-lens::record`, with no new port.
- **Weight.** A pivotal job scored against ground truth uses the same `w = 1 + contested + 2·upset`, with its own items removed and `upset` judged against the ground truth.
- **PR split.** Track records are a PR of their own; lessons (§3) and `lens why` (§5) follow in later PRs.
- **Interim limits (2026-11-05, ended by D112 in PR #1534).** Until D112, `claim_history` didn't carry everything the rules above need, so the first build was conservative. Each limit only makes more jobs unscored-pivotal. None scores a job against the board outcome, and all of them show in the `pivotal` count. The code and 599-build-plan.md §2 note them.
  1. *Author minimum.* A line rule doesn't carry `min_authors`. If removing the job's items would remove the lens as a distinct author, the job counts as pivotal.
  2. *Woken items.* The history keeps a woken item's append-time epoch and `scoring` flag, and has no `dormant` flag. An `Evidence(m)` reopen counts item m as live in the new epoch. `Dep` and `Intent` reopens wake nothing. A `Human` reopen wakes dormant items. BBP marks an item dormant only when it is `executed` evidence posted against a closed claim's status (counter while accepted, support while dropped) while a dep was closed, and the history doesn't show the dep. So if a `Human` reopen into the settlement's epoch exists and any item on the claim, from any author, fits the kind, direction and status test, every job on that line settlement counts as pivotal.
  3. *Golden provenance.* Only a `Failing` step shows a `golden:` result, so a passed golden set isn't visible. BBP keeps `failing` when `current` changes, and the history has no candidate steps, so a failing step can't be tied to the candidate current at settlement. The pure rule gives golden ground truth (drop was right) only when the failing report tested the candidate current at settlement. The `bbp why` path carries neither, so golden truth is withheld there until Q35. D93's required test runs on the pure rule.
  4. *Citation.* Evidence steps carry no refs, so a job whose own items include `executed` evidence gets no golden ground truth. This stands in for "its items cite that report".
  5. *Ended.* D112 (PR #1534) ends all four limits:
     - Line rules carry `min_authors`.
     - Reopen steps name the items they woke, and only those count in the new epoch.
     - Golden truth comes only from the holdout report that the status step of a line settlement names (`holdout`, BBP's `holdout_truth` on the state just after the change), on the `bbp why` path as well. That report is the latest non-error final report from a holdout candidate building the current code, under the task's holdout digest at that moment, on the tree the current candidate's latest report tested at that moment. So a later suite update or a moved tested tree can't leave an older report standing in. Any `golden:` profile failed means drop was right; any passed with none failed means accept was right; a named report with no `golden:` profile, or no named report, gives no truth. A runner-error report (`RunStatus::Error`) never becomes a `Report` step and is never truth.
     - A job whose items cite that report's id gets no truth from it, which replaces the `executed` stand-in.

     A history from an older bbp without `min_authors` is refused (`msg:<claim>: line has no min_authors`) rather than read under these limits. The refusal stays inside the record:
     - `lens run` logs `pass N track record not read: <error>` and keeps going, and each lens's context leaves its `record:` line out.
     - `lens record` exits 1 with the same message.
**Why.** These are implementation details inside the approved design. Each is the most reversible option: scores are computed when read, so a later rule change recomputes them from the stored rows. Only `golden:` sets are signed off by Nano, and a holdout lens can't be judged by its own report. A port would add to D58's approved list, which the build plan says nothing does.
**Rejected.** Storing points. Leave-one-out on human settlements. Treating a reversal as a separate source, ranked against golden. `holdout:` reports as ground truth. A `GroundTruth` port now. One PR for track records, lessons and `lens why`. Inferring an unknown post's id, or replaying it under a new op. Scoring an unsure job's known items against ground truth. Leaving the post-before-save window as an interim limit. Letting a retry's save clear an earlier attempt's `pending` without marking the row `unsure`, including a retry that posts nothing (an empty answer or a refusal).
**Tag.** [default] · remind-me: mem_6f0738d7778847d0b13fac1f7d458b68
**Key.** lel:599:track-record-build-defaults
**Source.** let-em-loose-expert, 2026-11-05, answering questions 1–4 and 6 from the #599 track-record build thread; D58, D93 (PR #1518), 599-build-plan.md §2, `bbp-claims-addendum.md` § Holdout suites (G1), `rusty_bbp::history::Rule`. Question 5 (a `lens record` subcommand) is OPEN_QUESTIONS Q34. Interim limits: coordinator follow-ups A and B, 2026-11-05; `claims_engine.rs` `accept_line`/`drop_line`; `rusty_bbp::history` `Change`, `Rule`; OPEN_QUESTIONS Q35. PR #1520 Codex findings on reopen activation and golden provenance, 2026-11-05; `claims.rs` item append (`dormant`), `ClaimReopened` fold, `on_artifact`. PR #1520 review fixes on the settlement step and partial posts, 2026-11-05 (commits 89490a8f1, 619b735c5); `Board::post` `PostError`. dottiusmaximus's re-review question on PR #1520, 2026-11-05 (commit 5fcf62541). PR #1520 Codex finding on duplicate board effects, 2026-11-05 (commit 570e88396, `round::partial`). PR #1520 Codex finding on posts lost before the row save, 2026-11-05 (run.rs:295-299, discussion_r4485013131); dottiusmaximus's follow-up on retries that post nothing, 2026-11-05 (comment 6667319872).

## D93. #599 track records score pivotal reviews against ground truth only

**Decision.** Option A plus ground truth. A pivotal review is one whose outcome flips once the lens's own evidence is removed. It is not scored against the board outcome, and each lens reports a pivotal count beside its points. Where the claim has ground truth (a golden-set test, a shadow-run result, a later Nano reversal), the pivotal review is scored against that instead. With no ground truth it is unscored and counted as pivotal. The 20-item calibration report shows, per lens: points, scored count, pivotal count, and pivotal-with-ground-truth count. Required tests: pivotal with no ground truth is unscored and counted; pivotal with ground truth is scored against the ground truth; a non-pivotal review is scored as before; a lens that flips an outcome it bet on earns nothing from the flip. This answers OPEN_QUESTIONS Q17.
**Why.** Ground truth isn't moved by the lens's vote, so scoring against it can't be gamed. Reporting the counts keeps "unmeasured" visible, so it doesn't read as "bad".
**Rejected.** Scoring pivotal reviews against the board outcome, which the lens itself moved. Leaving every pivotal review unscored, even where ground truth exists. The other Q17 options: pivotal reviews at w = 1, or dropping the pivotal rule.
**Tag.** [stated] · remind-me: mem_3f1158fb8fe0485697a8a713fc86469f
**Key.** lel:599:track-record-pivotal
**Source.** Nano, thread message cmsg_014AqbZs58L565hMV2pFkCX56GR1HMdW1176q2egkeFntF (2026-11-04), "Track-record question: option A, plus ground truth". OPEN_QUESTIONS Q17 (card #599 Q2). Numbered D93 (first drafted as D84) under the 2026-11-05 allocation that gives this thread's open PRs D92–D95. Confirmed by Nano's tap of option A, "Keep, report a pivotal count", on decision card cmsg_014AqbZs58L565hMV2pFkCX5FmbGRzqBvub8s2BWcnKhkV (thread cmsg_014AqbZs58L565hMV2pFkCX5Fiyuxpido5spNwMT4HHhuz), 2026-11-05T21:15:17Z (tap message cmsg_014AqbZs58L565hMV2pFkCX5E4QqeAo7EVN379KMrdxNJa). The card was posted before the 11-04 message and doesn't mention ground truth. The ground-truth scoring was confirmed when Nano told dottiusmaximus directly "1518 and 1520 I approve", after the queue had explained D93's pivotal-review ground-truth scoring. dottiusmaximus recorded this on PR #1518 (comment 6669751039, 2026-11-05T21:15:38Z) and PR #1520 (comment 6669752737, 2026-11-05T21:15:43Z). Neither comment claims the 11-04 thread message was retrieved independently.

## D94. Let Em Loose designs live in the repo, in their first draft PR

**Decision.** Every Let Em Loose design goes into `docs/projects/let-em-loose/` as part of its first draft PR, never only in `/mnt/project-files/` or session scratch. The rule is in the let-em-loose-expert pack (sources, step 4) and the let-em-loose row of the scoped `CLAUDE.md` rule.
**Why.** `/mnt/project-files/` doesn't survive between sessions: the #594 and #599 designs were both lost there.
**Rejected.** Keeping designs in `/mnt/project-files/let-em-loose/` or in session scratch.
**Tag.** [stated] · remind-me: mem_aff6060cd75743ef9807b92006c3f1c7
**Key.** lel:general:designs-live-in-repo
**Source.** Nano, thread message cmsg_014AqbZs58L565hMV2pFkCX56GR1HMdW1176q2egkeFntF (2026-11-04), "Design docs live in the repo, never in session scratch." Numbered D94 (first drafted as D85) under the same allocation. Confirmed when Nano told dottiusmaximus directly "1518 and 1520 I approve", after the queue had explained D94's designs-in-repo rule. dottiusmaximus recorded this on PR #1518 (comment 6669751039, 2026-11-05T21:15:38Z), which doesn't claim the 11-04 thread message was retrieved independently.

## D96. #708 orch runs the alien lens's probes itself, sandboxed

**Decision.** orch runs the alien lens's model-written probe tests itself, in a sandbox. A `SandboxProbes` adapter in `rusty_orch`, behind orch-lens's `Probes` trait, builds a scratch worktree of base plus the candidate's diffs. It runs `cargo test -p <crate> --test probe_<claim>_<n>` with `--no-run` first, then runs the test on the candidate and on base, all with no network. `rusty_orch` adds the in-workspace crates `rusty_sandbox` and `rusty_worktree` as dependencies (they are already workspace members and `[workspace.dependencies]`, so no external crate or version changes). This was on the card as option A's stated consequence, so Nano's choice covers it. D75 §6 assumed an "existing lens sandbox"; orch had none, and both crates were used only by `rusty_bbp_host` (`run_control.rs`, `confine.rs`). This entry replaces that assumption. v1 stays shadow-only, and the trait leaves room for v2 to move execution to the host.
**Why.** It keeps v1 shadow-only with no BBP change, and it reuses the host's crates and no-network confinement. Without probe runs, the §8 success bar can't be measured. The cost is a code-running path in orch. D20 still holds: the lens runner already extends orch, so this adds no fourth executor.
**Rejected.** (b) Running probes through the BBP host's run machinery: that is the deferred v2 BBP route and needs its own design. (c) Holding probe execution, which would ship hunts and probe generation with no runs and leave §8 unmeasurable.
**Tag.** [stated] · remind-me: mem_936fff49c7ec468fb8da5434da55ed73
**Key.** lel:708:probe-execution-in-orch
**Source.** Nano tapped option A, "Yes, orch runs them sandboxed", on hearthbot decision card cmsg_014AqbZs58L565hMV2pFkCX53jwAvbS5K1FLg3DH1ESfus (asked 2026-11-04T23:52:18Z, answered 2026-11-05T02:31:46Z), thread cmsg_014AqbZs58L565hMV2pFkCX5PRArQZK27dSqRZa2ZYPeC1. Option A's consequence read: "orch adds rusty_sandbox and rusty_worktree and runs probes with no network on a scratch base+diff tree, behind a trait so v2 can move it to the host." `/mnt/project-files/let-em-loose-708/708-slice4-plan.md` § Findings, 4d. Drafted as D89 and renumbered D96 on 2026-11-05 under the coordinator's allocation (D96–D99 for this thread), because main and open PR branches use D78–D95; meaning, key and tags unchanged.

## D97. #708 slice 4d: probe scratch trees and cargo time limit

**Decision.** Build detail inside D75 and D96.
1. **Scratch trees.** Trees go under the lens state dir (`--state`) at `<state>/alien/probes/<task>/<claim>-<n>/`. There is one tree for the candidate (base, the candidate's diffs and the probe file) and one for base (base and the probe file). A guard removes both after that probe's runs, whatever the result, and the runner removes any leftover `<state>/alien/probes/` when it starts. The candidate's cargo target dir, `<state>/alien/target/<task>/<claim>`, persists between that hunt's probes as a build cache, is emptied when a hunt starts, and can be deleted at any time.
2. **Time limit.** Each cargo invocation, the `--no-run` build and then the test run, has its own wall-clock limit: the named const `PROBE_CARGO_LIMIT`, 10 minutes. Cargo runs `--offline` inside the no-network sandbox. A timeout on the candidate, in the build or the run, is reported as `Run::BuildError`, so its probe row is `error` with a "timed out" note and never counts as a finding. A timeout on base is returned as a `Probes::run` `Err`: no probe row and a "not run" note, never `new-code-fail`. Failures of the worktree or sandbox setup are `Err` too. The orch-lens `Run` and `Outcome` types do not change. A base build killed by a signal is handled like a base timeout.
3. **Isolation.** Each tree gets its own new temp dir (`<name>-tmp`, also its `HOME`) holding a new private cargo home. Base builds into a target dir inside its own temp dir, never the candidate's cache, so nothing a candidate run wrote reaches base. Host-side writes into a tree never go through a symlink, because the candidate's diffs can add them. Every directory from the tree root down to the crate's `tests` must be a real directory, and the probe file is created new (`O_EXCL`). A site path under a symlinked directory names no crate. A refused placement is an `Err`, so the probe is not run.
**Why.** D75 §6 states no time limit and no location, so this is implementation detail. One const, the existing types and state that can be removed are the most reversible choices. Only a probe that passes on base and fails on the candidate is a regression. A hang therefore can't be counted as one, and a base timeout can't separate pre-existing from regression from new-code-fail.
**Rejected.** A system temp dir, which leaves trees outside the state the operator manages. Mapping a candidate run timeout to `Failed`, which could turn a hang into a false regression. Mapping a base timeout to `BuildError`, which would record `new-code-fail` wrongly. A new `Run::TimedOut` variant, an orch-lens public API change that isn't needed yet.
**Tag.** [default] · remind-me: mem_f7977776fd4044d081d68c7525aa514b
**Key.** lel:708:sandbox-probes-limits
**Source.** The #708 slice 4d build questions, 2026-11-05. D75 and design §6. D96. `orch-lens` `src/alien.rs` `outcome`. PR #1500 `src/hunt.rs` `Probes::run` (where `Err` means the probe did not run). Slice 4c rule: unrun probes are never written as `error`. Item 1's cache scope, the signaled-base rule in item 2 and item 3 were amended 2026-11-05 after review of PR #1511 by dottiusmaximus and Codex (builder default, not a Nano decision). The shared cache was narrowed because candidate code can write to it. Drafted as D90 and renumbered D97 on 2026-11-05 with D96, for the same collision; meaning, key and tags unchanged.

## D98. #708 alien hunt reads the candidate and its diffs through `get_artifact`

**Decision.** In slice 4b the lens runner reads the claim's `current` candidate, then each of its diffs, with `get_artifact`. Each artifact's first read is charged once to the lens principal under R11, against the task's `reads` total and not the claim's evidence budget. That fits §3, whose "nothing is debited" is about the claim's budget (addendum § Budgets keeps the two apart). Build detail:
1. If the role lacks `Read(Candidate)` or `Read(Diff)` (`role_forbidden`, which is rejected before any charge), the claim is not eligible. The runner prints the refusal once per run on stderr, writes no hunt marker (D78) and does not fail the run. Every other `get_artifact` error goes through the runner's usual error path.
2. Whether the candidate touches a `.rs` file comes from the diff text of all its diffs: any `--- a/`, `+++ b/`, `rename from`, `rename to` or `diff --git` path that ends in `.rs`, with `/dev/null` ignored.
3. If the combined diff text is longer than the enumerate prompt's window (a named const in `orch_lens::alien`), the hunt is skipped, not truncated. Nothing is spent on a model call, and no probe row and no hunt marker are written. The runner prints one stderr line per claim per run. Whether to hunt oversized diffs file by file is open as OPEN_QUESTIONS Q18.
**Why.** These are implementation choices inside the approved D75 design. Each one is the most reversible option. A refusal or a skip never escalates the task or fails a run, and it records no hunt, so a later fix makes it retry. A truncated diff would make the suspects unreliable. Diff artifacts carry text, not a file list.
**Rejected.** Failing the run when a role is refused. Truncating oversized diffs. Recording a skip as a hunt.
**Tag.** [default] · remind-me: mem_17ea768d43f24f95944d46d7abb9836d
**Key.** lel:708:alien-candidate-reads
**Source.** let-em-loose-expert, 2026-11-05, answering the #708 build thread's slice 4b questions. `708-alien-lens-design.md` §2–§3, D75, D78; `claims_engine.rs` `get_artifact` (R11 per principal and artifact); `engine.rs` `get_artifact_record`; `bbp-claims-addendum.md` § Budgets and § Reads, delta and subscriptions. Drafted as D87 and renumbered D98 on 2026-11-05 to avoid colliding with #1496; meaning, key and tags unchanged.

## D99. #708 slice 4c: `lens run --alien`, its config entry and its trigger

**Decision.** Build detail inside D75, D78, D96 and D98.
1. **Config.** The lens config takes an optional `"alien": {"id", "prompt", "providers"}`. Its id is its own BBP role and may not be an ordinary lens's id. Its providers must be CLI ones, because its calls use read-only tools (design §3). It follows every domain and has no `may_post`, so it posts nothing. Its prefix is intent, rules and its prompt, with no post protocol (`context::raw_prefix`).
2. **When.** `lens run --alien` (off by default) runs one alien pass after the ordinary passes, and only when they end quiet or at `--max-passes`. It does not run after a halted round or a task ceiling. Before any pass, it checks the `alien` entry, the task id (one path component), the toolchain and the `--repo` repository, opens the lens's session and removes leftover `<state>/alien/probes/` (D97), so a missing piece costs nothing.
3. **Trigger.** Until #596's value score exists, only irreversible claims are hunted, and there is no control sample (D75 Q1). "Every review lens has recorded its blind outcome and owed look-harder" (§2) means this: each lens that may post evidence and follows the claim has a blind pass in the claim's current epoch, and no look-harder is still owed under the scheduler's own rule (`schedule::reviews_settled`). A claim that no review lens follows is not settled. The cheap checks come first, then the candidate is read (D98).
4. **Skips.** If no alien provider is cleared for the claim's class, the base is not a full lowercase commit id (it reaches `git worktree add`), the probes cannot be set up (item 6), or no provider takes the enumerate call, the claim is skipped as D98 skips one: one stderr line, no row, and a retry next run. A ceiling before the enumerate call ends the pass. The probe rows are saved before the hunt row, which is the "hunted" marker (D78).
5. **Memory key.** "Already hunted" is keyed by task id, claim and candidate, as the meter is keyed by task id. So that a same-named task from another BBP directory cannot be mixed in, `--alien` binds each task in a state dir to one board (`<state>/alien/boards/<task>` holds `run::board`'s identity) and refuses another. Keying the rows by board would change the hunt row's schema; the binding needs no schema change. The state root is made absolute, since the sandbox refuses relative paths.
6. **Preflight.** Before the first call of a hunt, the candidate tree (base plus every diff) is built once and removed. A base missing from `--repo` or a diff that does not apply is then a skip (item 4), not a recorded hunt whose probes could never run.
**Why.** These are implementation choices inside the approved design, and each is the most reversible one. Ordinary lenses must have `may_post`, so the alien lens needs its own entry. A skip that records nothing can't hide a claim for good. Running after a halt would spend while the runner is failing.
**Rejected.** Making the alien lens an ordinary lens with an empty `may_post`, which config forbids and which would mix it into the scheduler (D78). Running the pass after a halt or a task ceiling. A new `HuntRow` key field. Building the candidate tree only inside the probe runs, which records a hunt whose probes could not run. Items 5 and 6 were amended 2026-11-05 after Codex review of PR #1524.
**Tag.** [default] · remind-me: mem_cbd770c24a464ce881d6173e02d28402
**Key.** lel:708:alien-run-pass
**Source.** The #708 slice 4c build, 2026-11-05 (builder default, not a Nano decision). `708-alien-lens-design.md` §2–§4, D75, D78, D96, D97, D98. `orch-lens` `src/config.rs`, `src/schedule.rs`. `rusty_orch` `src/lens/hunts.rs`, `src/lens/run.rs`. Last number in this thread's D96–D99 allocation.

## D100. Design mux-hosted agent ptys (D20 and D66's launch path reopened for that design)

**Decision.** Nano chose to design, not build, rusty_mux hosting the ptys of Let Em Loose agents (he asked whether the lens runner could be a mux-hosted agent). For that design only, D20 (no fourth executor) and D66's approved #600 builder launch path (the orch-bbp builder launch profile) are reopened. D25 still applies: the design goes on a card and Nano approves it before any code. This does not by itself decide that the mux becomes an executor or that process lifecycle leaves orch and `bbp mod`; those are the design's questions, along with the collisions in the convergence brief (sandbox has no Unix sockets, `RUSTY_MUX_SOCKET` inheritance against D13, input lease against D8/D13, mux status not being evidence under D3/D22). Until a design is approved, D20 and D66 stand as written.
**Why.** Nano wants agents visible and hosted in mux panes. Designing first keeps the choice reversible.
**Rejected.** A watch-only card after #600 (the recommended option A). A watch-only card now (option B).
**Tag.** [stated] · remind-me: mem_8d721e801bdf4d65a98e6035ad7c6b37
**Key.** lel:mux:hosted-agents-design
**Source.** Nano tapped option C "Design mux-hosted agents" ("The mux hosts agent ptys. This reopens D20 (no fourth executor) and the approved #600 design.") on decision card cmsg_01WgyiM31RsSnZTgNuPX2VE4MQRCC8E9wvaXezDJg8oqev ("Choose how agents should appear in rusty_mux panes"), 2026-11-04T22:28:51Z; preceded by thread message cmsg_01WgyiM31RsSnZTgNuPX2VE4Nuc7mwNdskgzVg6vK8gWfC (20:07Z), "could the lens runner not be a mux hosted agent?". Context: remind-me mem_d92731e7311c4e90ae9256036eff3cd1 (rusty_mux stays an agent substrate, no orchestration), PR #1470 roadmap arc 4. Numbered D78 on PR #1496's branch; moved to D100 on 2026-11-05 because main assigned D78–D88 first.
**Superseded 2026-11-04 by D103.** Nano decided that agents get mux-hosted ptys, so D100's "design only; doesn't decide that the mux hosts" framing no longer holds. Design first (D25) still applies.

## D101. Tools go through the gateway, and the agent process is jailed

**Decision.** #726's "every action passes through the sandbox via ACP" is replaced by two parts. First, tools go through the gateway: it extends agentgateway-mcp, not rp-mcp, and enforces per call on everything that leaves the jail (push, PR, merge, board, secrets, network). Second, the agent process is jailed, which limits what it can reach: namespaces and a cgroup, overlayfs mounts plus rusty_sandbox Landlock, egress denied by default except to the gateway, and seccomp. No secrets go inside; the agent gets only a short-lived token scoped to the lens and the claim. An agent_cloud microVM around it is optional, and required for untrusted agents. The agent's built-in tools stay on; edits inside the jail land only in the agent's own throwaway layer. Audit comes from a witness outside the jail, not from the agent: the upper-layer diff, an exec log (audit/eBPF by cgroup) and the gateway's tool-call log, posted on the claim as hashed digests. Denials and out-of-scope writes are posted right away. ACP `session/update` is self-reported and low-trust; a mismatch with the witness counts as evidence against the claim. ACP is the adapter orch uses to drive agent sessions (compared with the existing executors on #594), not a security boundary. Holes to plug: shared `.git` (a read-only object store, with a per-agent clone via `objects/info/alternates`) and shared sccache (read-only for critics, content-keyed writes for builders).
**Why.** Spike #727 showed ACP can't enforce anything: the Claude Code adapter stopped delegating fs and terminal in v0.18.0, Codex runs commands in its own sandbox, ACP v2 drops client fs and terminal, and `request_permission` is only a prompt. Risky actions all leave the jail through tools or the network, where the gateway and egress rules can govern them.
**Rejected.** Every action passing through the sandbox via ACP. Building the gateway on rp-mcp.
**Tag.** [stated] · remind-me: mem_b37d92b6e738462b95873adb4d4250ea
**Key.** lel:726:gateway-and-jailed-agent
**Source.** Mill Board card #726, comment by claude-cloud at 1793816610843 ms, "Decisions, Nano, 2026-11-04 (after spike #727)", D-a. Nano asked for it to be in this file in thread message cmsg_01WgyiM31RsSnZTgNuPX2VE42EMPL7EXicY3bTWURHCCkG (2026-11-04T23:51:22Z). Numbered D79 on PR #1496's branch; moved to D101 on 2026-11-05 because main assigned D78–D88 first.
**Amended 2026-11-25 by D182.** The sccache clause now reads: shared sccache is read-only to every agent; builders write per session only, and orch's trusted build of `main` refills the shared cache.
**Amended 2026-11-28 by D256.** The shared cache is now orch's `target/` built from `main`, reflinked per builder session, not sccache; the read-only rule from D182 stands.

## D102. orch and the gateway stay separate

**Decision.** orch decides: it composes the lens, picks the model, drives the ACP session and mints the token. The gateway enforces: it checks the token, applies the TOML lens policy, filters tools and passes identity upstream. The gateway runs as its own process, as a security boundary, while orch stays a monolith. Neither imports the other; their shared contract is the lens/policy schema plus the token's claims, kept in Factory config. The gateway also serves callers orch didn't launch. Upstream modes: stateless servers are pooled, with identity sent on each call (remind-me, Mill Board, Tick, web); GitHub is pooled per credential; stateful servers get a session per agent (sandbox fs/shell, browser, REA); unknown servers default to per-session. Gmail, Drive and Calendar aren't exposed. The gateway sets the actor on Mill Board and `written_by` on remind-me from the token, and strips any actor value the agent supplies. Build order (from #727): session tied to token (S), identity passed upstream (M), per-session upstream connections and teardown (L+M), TOML lens policy (M), sandbox fs/shell MCP (M), process jail (L), skill libraries (M).
**Why.** Separation of duties: a bug or prompt injection in orch can't bypass enforcement. Hard fault isolation around a security boundary is a valid reason to run a separate service.
**Rejected.** Enforcement inside orch. Either side importing the other.
**Tag.** [stated] · remind-me: mem_4c1e425c3d2b4903b3cd6f6aae5e37e6
**Key.** lel:726:orch-gateway-separate
**Source.** Mill Board card #726, comment by claude-cloud at 1793816610843 ms, "Decisions, Nano, 2026-11-04 (after spike #727)", D-b. Nano asked for it to be in this file in thread message cmsg_01WgyiM31RsSnZTgNuPX2VE42EMPL7EXicY3bTWURHCCkG (2026-11-04T23:51:22Z). Numbered D80 on PR #1496's branch; moved to D102 on 2026-11-05 because main assigned D78–D88 first.

## D103. Agents get mux-hosted ptys (supersedes D100; reopens D20 and D66)

**Decision.** Let Em Loose agents run in rusty_mux-hosted ptys. This supersedes D100's narrower "design only, doesn't decide that the mux hosts" framing, and deliberately reopens D20 and D66 (see their Reopened notes). The design follows six constraints:
1. **orch decides, mux hosts.** orch requests a block. The block's process is the jail launcher (rusty_sandbox plus #726's mounts, seccomp and token, D101), which execs the agent. The design specifies the mux API orch needs (open, kill, quiesce, process-group and slot-hold semantics) and shows that D20's guarantees still hold.
2. **The mux socket never enters the jail.** The `RUSTY_MUX_SOCKET` scrub stays in orch-bbp's SCRUB. The pty crosses the boundary; the control socket doesn't (D13).
3. **Human input is off by default.** Takeover is explicit, and every takeover and input batch is recorded on the board against the claim. The design proposes the BBP event shape as an ask-first schema change.
4. **Record vs. display.** The block shows orch's ACP `session/update` stream and the live pty. Evidence stays the witness diff and exec log plus the gateway log (D101). Mux scrollback is never evidence.
5. **Topology.** The mux server runs on BaileyAi (D53); rusty_term on Nano's desktop attaches remotely. The design checks whether rusty_mux supports remote attach and, if not, sizes the work.
6. **Scope.** #600 builders first, then lens sessions under #726. Codex stays a one-shot lens in v0 (D64).
Design first (D25): the design doc goes in `docs/projects/let-em-loose/` for Nano's approval; no code. Rusty Term owns the mux and term side, LEL owns orch launch, the jail and board events: one cross-project card, one PR per side.
**Why.** Nano wants agents to live in mux blocks, one environment instead of a watcher over logs. Keeping orch as the decider, the jail as the block's process and the witness as the only evidence keeps D13, D3 and D22 intact.
**Rejected.** A watch-only card after #600 or now (D100's options A and B). Treating mux scrollback or the ACP stream as evidence.
**Tag.** [stated] · remind-me: mem_833a5f7ac502415a90e7747bb23fc815 (supersedes mem_8d721e801bdf4d65a98e6035ad7c6b37 and mem_ed61a2115b084bbf8798285bcbeeac86)
**Key.** lel:mux:agents-get-mux-hosted-ptys
**Source.** Nano, thread message cmsg_01WgyiM31RsSnZTgNuPX2VE42EMPL7EXicY3bTWURHCCkG (2026-11-04T23:51:22Z), thread cmsg_01WgyiM31RsSnZTgNuPX2VE4KPB5ARgEwMpYqdBDPfmTDb: "Nano decision 2026-11-04: Option C [stated]. Agents get mux-hosted ptys. This deliberately reopens D20 and D66; log both as reopened, with this as the reason." Numbered D81 on PR #1496's branch; moved to D103 on 2026-11-05 because main assigned D78–D88 first.
**Approved 2026-11-05 (D104).** The design for this decision is approved; see D104.

## D104. The mux-hosted agent ptys design is approved (re-closes D20 and D66)

**Decision.** Nano approved `docs/projects/let-em-loose/mux-hosted-agents-design.md` with all eight §10 recommendations:
1. The design is approved as a whole. D20 is re-closed as "orch is the only executor; the mux hosts ptys" (§3). D66 is re-closed with the #600 builder launch through the mux `Launch`; its lease, sandbox, wall clock and mirror are unchanged.
2. The BBP takeover events in §5 are approved as shaped: `takeover_started`, `takeover_input` and `takeover_ended`, the human verb `takeover`, log schema 6 for claims tasks (earlier logs byte-identical), and `human_touched` on the candidate manifest and `claim_card`. This clears that ask-first schema change; scoring is unchanged and takeover doesn't count toward `min authors`.
3. Takeover input is recorded as-delivered with a hash chain, not write-ahead.
4. Mux §9 rows 1, 2, 3, 5 and 8 start now; 4 and 6 are deferred, with a viewer program for 6. This is also a Rusty Term decision: this is the LEL view, and the Rusty Term pack records its own.
5. A granted input lease survives rusty_term's reconnect grace until its `until`, and is refused on re-ask once revoked. This keeps rusty_term D44 and D46.
6. Remote attach: (a) Windows `--ssh` plus the C26 map entry `nano → orch-runner` first; (b) a mux client inside rusty_term later.
7. #600 starts `lel-jail` on rusty_sandbox, seccomp and cgroup; the #726 layers (overlay, gateway-only egress, the witness) come later behind the same `jail.json`.
8. Lens sessions in blocks (the D8 and D54 conflicts) are decided when #726 reaches lens sessions. Nothing changes now; lenses stay orch-side and one-shot.
Each side may now start its PR under card #732 (§11). Review and merge gates still apply.
**Build note (D105, D106).** Item 2's "log schema 6" is implemented as new claims-mode events under schema 5, with no bump (D105), and `human_touched` is derived in the fold (D106). The events, the verb, payloads, visibility and the byte-identical guarantee are as approved.
**Amended by D109.** Item 2's event set gains `takeover_closing`, and `takeover_ended` is host-only.
**Confirmed (reported) 2026-11-05.** dottiusmaximus reported on PR #1496 (https://github.com/Rusty-Mill/rusty_mill/pull/1496#issuecomment-6670572840, 2026-11-05T21:55Z) that Nano confirmed in the queue conversation: "1496 is approved". The reviewer counts this as fresh owner approval of the PR's mux-hosted agent design. It is a reviewer's relay, not Nano's own record, so the tag stays `[stated]` on the decision card below. The reviewer notes that the earlier decision cards weren't retrieved independently. The approval doesn't authorize a merge, a live launch, a host operation or spending, and review and CI gates still apply.
**Why.** Design first (D25) on D103. Both experts checked the design against the code. orch stays the only executor and the mux only hosts ptys, so D20's guarantees and D13 hold, and evidence stays the witness (D101). This closes OPEN_QUESTIONS Q13 (design §6: builder session files under `<dir>/builders/<claim>/<n>/`).
**Rejected.** Approving the design but holding the takeover schema for a separate review (option B). Changes first (option C). Write-ahead recording.
**Tag.** [stated] · remind-me: mem_fe60aaf6dae240b8b820ef918c6dca4f
**Key.** lel:mux:hosted-agent-ptys-design-approved
**Source.** Nano tapped option A "Approve as recommended" ("§10 items 1-8 take the recommended answers, the takeover schema change is approved, and each side can start its PR.") on decision card cmsg_01WgyiM31RsSnZTgNuPX2VE41VyDsxTHxmCrXAPxQnCpra ("Approve the mux-hosted agent ptys design with all eight recommendations?"), 2026-11-05T00:00:23Z, thread cmsg_01WgyiM31RsSnZTgNuPX2VE4KPB5ARgEwMpYqdBDPfmTDb. Numbered D82 on PR #1496's branch; moved to D104 on 2026-11-05 because main assigned D78–D88 first.

## D105. Takeover events go under claims log schema 5, with no schema 6 bump

**Decision.** `takeover_started`, `takeover_input` and `takeover_ended` (D104 item 2) are added as claims-mode events under `LOG_SCHEMA_CLAIMS` = 5 and written only when a takeover happens. There is no log schema 6. The event names, the human verb `takeover`, payloads and visibility are as approved; only D104's "log schema 6" wording changes.
**Why.** The design's aim was "earlier logs stay byte-identical; nothing is written when there's no takeover", and this meets it with a smaller change. #597 set the precedent under the accepted contract: `HoldoutExtended`, `HoldoutUpdated` and `holdout_digest` were added under schema 5 (addendum § Schema and API changes item 12). `Event` is an externally tagged serde enum with no catch-all, so a build that predates takeover refuses a log containing one rather than misreading it; the variant is the fence. A bump would make every new claims task unreadable to older builds even with no takeover, and `state.rs` takes claims mode from `schema == LOG_SCHEMA_CLAIMS`. Nano can't tell the two apart without reading the code.
**Rejected.** Log schema 6 for every new claims task. An open-time opt-in flag.
**Tag.** [default] · remind-me: mem_6385fa126f2349c09e26b166d4e2c5e7
**Key.** lel:mux:takeover-events-under-schema-5
**Source.** Caller question from the #732 LEL build, 2026-11-05; `rusty_bbp/src/event.rs` (`LOG_SCHEMA_CLAIMS`, `HoldoutExtended`, `HoldoutUpdated`), `src/state.rs`; bbp-claims-addendum.md § Schema and API changes items 1 and 12; D104. Numbered D83 on PR #1496's branch; moved to D105 on 2026-11-05 because main assigned D78–D88 first.

## D106. `human_touched` is derived in the fold, not stored

**Decision.** `human_touched` (D104 item 2) is computed by the claims fold and shown on `claim_card` and in the inbox; it isn't a stored field on the candidate manifest. A candidate submitted for claim c is `human_touched` when a `takeover_started` on c in the same epoch comes before it, whether or not that takeover is still active when the candidate is submitted. Scoring is unchanged, and a takeover doesn't count toward `min authors`.
**Why.** Nano sees the same flag either way, and a derived flag writes nothing to the log, so it can change without a schema change. Design §5 marks a candidate "stored from a session that had a takeover", so a takeover that ended before submission still counts; "active at submission" would miss it. Over-marking is the safe direction.
**Rejected.** A stored `human_touched` manifest field. Marking only candidates submitted while a takeover is active.
**Tag.** [default] · remind-me: mem_2d7809b2d14348079cb2974291b865d6
**Key.** lel:mux:human-touched-derived-in-fold
**Source.** Caller question from the #732 LEL build, 2026-11-05; mux-hosted-agents-design.md §5 "Effect on claims (v0)"; D104. Numbered D84 on PR #1496's branch; moved to D106 on 2026-11-05 because main assigned D78–D88 first.

## D107. `lel-jail` v0 launch contract: `orch-jail` crate, `jail.json` fields, setup order, tests

**Decision.** Implementation defaults for the v0 jail launcher inside the approved design (D104 item 7; mux-hosted-agents-design.md §2 step 5, §4, §8 item 1):
1. **Crate.** `crates/apps/rusty_orch/crates/orch-jail`: a lib with `JailSpec` (sans-IO parse and validate of `jail.json` through `rusty_serde`) and the bin `lel-jail`. orch-bbp's builder launch (slice 6) writes the spec with the same type. Design §11's "in orch-bbp" is the PR's work split, not a crate layout.
2. **`jail.json` v0 fields.** `cgroup` (absolute, under `/sys/fs/cgroup/`, no `..`), `status`, `cwd`, `read`, `write` (absolute roots; `cwd` inside a write root), `limits` {`cpu_secs`, `memory_bytes`, `file_bytes`, `open_files`, `processes`}, `env` (exact name/value list; any `RUSTY_MUX_*` name is refused, D13), optional `token` {`file`, `var`} (the file is outside every read and write root; `var` must not repeat an `env` name), `program`, `args`. Unknown fields are refused. There is no `sockets` field: v0 is fixed to `Sockets::InternetOnly`, so the file can't weaken it. Mounts, overlay and the network namespace are added later behind the same file (§8).
3. **Setup order.** Validate; require fds 3 and 4 open (fail closed); join the cgroup through `<cgroup>/cgroup.procs`; `close_range(5, max)`; read the token; hand off to `rusty_sandbox::run_helper` with `Sockets::InternetOnly` (the same profile the bbp_host harness uses, `rusty_bbp_host/src/confine.rs`). A failure before the handoff writes the status file, prints to stderr (the pty) and exits 125 (`SETUP_FAILED`). v0 unshares no namespaces: §2 step 5's namespace list is the #726 target, and D104 item 7 and §8 put those layers later.
4. **Tests in this slice.** Spec unit tests (happy path, relative path, unknown field, `cwd` outside the write roots, a `RUSTY_MUX_*` env name, a token file inside a root). A Linux integration test that runs the built `lel-jail` and checks the exec'd program sees only fds 0–4, `RUSTY_MUX_SOCKET` is unset and `socket(AF_UNIX)` fails, plus fail-closed when fd 3 or 4 is missing. It skips with a printed reason when no writable cgroup is available. §4's "the socket path doesn't exist" test waits for the mount namespace; in v0 Landlock keeps the path out of reach. Holder tests are slice 5.
**Known v0 gap.** `InternetOnly` allows any IPv4/IPv6 egress. 600-builder-session-design §4.3 wants none except the Claude endpoint, and the mirror makes dependencies offline. Enforcing that needs the network namespace, which D104 item 7 (newer and [stated]) defers with gateway-only egress. This is not a reversal.
**Why.** A separate crate keeps Linux and `rusty_sandbox` dependencies out of orch-bbp, which has none today, and gives the writer and the reader one type. Reusing the existing helper and socket profile is the most reversible choice inside the approved design.
**Rejected.** A bin inside orch-bbp. A configurable `sockets` field in v0.
**Tag.** [default] · remind-me: mem_bfc73721060b45989e4f32393bcd3c52
**Key.** lel:600:lel-jail-v0-launch-contract
**Source.** Caller question from the D104 slice 4 thread (`lel-jail` v0), 2026-11-05; mux-hosted-agents-design.md §2, §4, §8, §10 item 7; D101, D104; `rusty_sandbox/src/helper.rs`; `rusty_bbp_host/src/confine.rs`. Numbered D85 on PR #1496's branch; moved to D107 on 2026-11-05 because main assigned D78–D88 first.

## D108. #600 cgroup holder, slot hand-off and cgroup `quiesce`

**Decision.** Implementation defaults for slice 5, inside the approved design (D104; mux-hosted-agents-design.md §2 step 3, §3, §11):
1. **`bbp slot-hold --cgroup PATH`.** After stdin reaches EOF, the holder waits until `<cgroup>/cgroup.events` reads `populated 0`, not until a process group is empty. At `--deadline-ms` it writes `<cgroup>/cgroup.kill`, waits until the cgroup is empty, then exits. In this mode it never calls `killpg`.
2. **The slot fd.** The holder takes the slot itself through the existing `slots.rs` (one implementation of the slot and `capacity` contract; orch-bbp stays CLI-only and doesn't link `rusty_bbp_host`). orch, the holder's parent, takes a dup of that same open file description with `pidfd_getfd` (`rusty_libc`'s pidfd calls; SCM_RIGHTS over a socketpair would do the same), and orch passes it to the mux as fd 3 (§2 step 4, D107). The holder, orch's copy and the jail's copy then share one lock, as §3 requires.
3. **The cgroup directory.** A separate command, `bbp cgroup-open --dir D --task T --cgroup PATH`, writes the record `mod/<task>.cgroups/<name>` first, then creates the directory, as `groups.rs` records a group before anyone joins it. So no cgroup exists unrecorded after a crash. This replaces §2 step 2's "orch creates the cgroup", a wording detail: the cgroup still exists, empty, before `Launch`.
4. **`bbp quiesce`.** For an ended task (as today), it also settles `mod/<task>.cgroups/*`. A populated cgroup gets `cgroup.kill` and a wait. An empty one is removed with `rmdir`, then its record goes. Killing by path is safe without the holder because each path is unique (`lel/<task>/<claim>/<n>`). It answers `true` only once every recorded cgroup is gone (§3).
**Amended 2026-11-05 (PR #1507).** The record and `mkdir` step moved from the holder into `bbp cgroup-open`, with the same order. Slot-taking and the fd hand-off move to slice 6 with their first caller; until then the slot reaches `slot-hold --cgroup` on stdout. The hand-off uses `pidfd_getfd`, not SCM_RIGHTS. It needs ptrace-attach rights over the holder (Linux 5.6 or later; a Yama `ptrace_scope` of 2 or more refuses it), so a refusal must fail the launch closed, never launch without fd 3.
**Amended 2026-11-05 (PR #1496 review, Codex comment 4484772928).** Items 1, 3 and 4 above summarise an earlier draft; the merged contract (`rusty_bbp_host/src/cgroups.rs` `open`, `hold`, `settle`; README § Admission, the cgroup paragraph) wins:
- Item 3: `bbp cgroup-open` runs under the task's cgroup lock (`mod/<task hash>.cgroups.lock`) and refuses an ended task. It records the intent `mod/<task hash>.cgroups/<digest>`, then claims the path for the task with an exclusively created `mod/cgroup-owners/<digest of the path>` (drafted and renamed in whole, under one lock shared by every task; refused if any claim is the same path, an ancestor or a descendant), then creates the cgroup exclusively, and only then marks the record `created <inode>`. A failed open takes its record and claim back. The path must sit below `/sys/fs/cgroup/` and below this control directory's scope: exactly one name in it starts with `lel-store-`, the 16 hex digits `bbp cgroup-scope --dir D` prints. There is no `lel/<task>/<claim>/<n>` layout.
- Item 1: `slot-hold --cgroup` opens the cgroup once, after `cgroup-open`, and reads and kills through that handle; from the deadline it writes `cgroup.kill` at every look that doesn't find the cgroup empty. A failed read or kill is reported and retried, never taken for emptiness.
- Item 4: path uniqueness alone does not make a kill safe, and quiesce never kills by path. Under the same lock, it touches a cgroup only when the record is marked `created <inode>`, the task holds the claim, and the cgroup opened at the path has the recorded inode; it reads, kills and empties it through that pinned handle. Populated: `cgroup.kill`, answer stays `false`. Empty: its empty child cgroups (deepest first), then it, then the claim and record are removed. A bare intent, a record whose task doesn't hold the claim, or a cgroup made again at the path is left alone; the record is dropped, with the claim only if its task holds it, so a pre-existing or foreign cgroup is never killed or removed.
**Why.** The design shows the holder as "an evolution of `bbp slot-hold`" and lists cgroup-based `quiesce` in `bbp` (§11), so these flags are inside what Nano approved. The hand-off keeps §3's "fd 3 inherited into the jail" guarantee without a second slot implementation.
**Rejected.** orch-bbp linking `rusty_bbp_host` to call `Slots` in-process, which breaks its CLI-only boundary. Alternative B, where no slot fd goes into the jail: if the holder dies while the agent lives, the slot is freed early. That drops §3's kernel-lock guarantee and changes §2 step 4 and D107, so it would need Nano.
**Tag.** [default] · remind-me: mem_5de884e478294bc8bc17ad735a185d32
**Key.** lel:600:cgroup-holder-and-quiesce
**Source.** Coordinator question for D104 slice 5, 2026-11-05; mux-hosted-agents-design.md §2 steps 1–4, §3, §11; D104, D107; `rusty_bbp_host/src/slots.rs`, `groups.rs`, `moderator.rs` (`quiesce`), README § slots; amendment: merged `cgroups.rs` and README § Admission (cgroup paragraph), Codex review comment 4484772928 on PR #1496. Numbered D86 on PR #1496's branch; moved to D108 on 2026-11-05 because main assigned D78–D88 first.

## D109. Takeover end drains delivered input through `takeover_closing` (amends D104 item 2)

**Decision.** A takeover ends in two steps:
1. **`takeover_closing` {`takeover`, `reason`, `at`}.** New claims-mode event. The human's `TakeoverRelease` writes it with reason `released`; `Close` and `Cancel` write it for every live takeover, before the state change, with reason `turn_ended`. Input permission ends at `at`. There is no second release and no reopening.
2. **Drain.** The host may still record `takeover_input` until `min(until, closing at)` + `TAKEOVER_DRAIN_MS` (10 s).
3. **`takeover_ended`.** Host-only, written once, totals taken from the fold, with the reason the takeover closed with. A takeover with no `takeover_closing` ends `expired` (after `until`), `revoked`, `turn_ended` or `mux_lost`, never `released`. `bbp takeover-ended` accepts `--reason released` for a drained released takeover.
4. **Terminal guard.** On a Closed or Cancelled task, only those two host writes for a closing takeover pass (`claims_engine::closing_audit`); everything else is still refused as terminal.
Still under claims schema 5 (D105): no bump. D104's events, verb, visibility and hash chain are otherwise unchanged.
**Why.** Recording is as-delivered (D104 item 3), so input the mux had already delivered could be lost if the end was recorded before orch posted its last batches. Stopping input at `at` and giving the host a bounded drain keeps the audit complete and still fails closed.
**Rejected.** Release only asks orch to end the takeover (the human writes nothing). Accepting the loss.
**Tag.** [stated] · remind-me: mem_b63239cb445d4a49a078d1a45590fa4e
**Key.** lel:mux:takeover-closing-drain
**Source.** Nano tapped option A, "Add a takeover_closing event", on thread decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE46GHhPehbN6LFb6VXZh2ZpE` at 2026-11-05T03:14:32Z. The card asked: "How should #1502 keep the last typed batch when you release a takeover or close the task?" Earlier, and first recorded: owner approval relayed by dottiusmaximus in a GitHub comment on PR #1502, https://github.com/Rusty-Mill/rusty_mill/pull/1502#issuecomment-6646844427 (2026-11-05T01:13Z), quoting the exchange: "#1502 needs a small audit-schema decision: delivered input can be lost when a takeover ends. I recommend adding a closing state that briefly drains already-delivered input before the host records the end. Are you okay with that?" Owner: "👍". Built in PR #1502 (head b5dd857e) and PR #1504 (head e4050a03). Numbered D87 on PR #1496's branch; moved to D109 on 2026-11-05 because main assigned D78–D88 first.

## D110. #704 slices 4–5: cleanup trigger and calibration build defaults

**Decision.**
- Slice 5 (calibration) goes before slice 4. It depends on no open definition, and Nano needs its numbers before the D88 time box ends.
- Calibration runs `erosion check` locally over git history, with no provider calls. The candidate is each merge commit and the base is its first parent. The report gives per-PR deltas, p50 and p90 for each metric, `unmeasured` counts (D45) and gaming signals (function count or total CC rising while concentration falls). It proposes p90 limits only; Nano sets them (D42, Q9, Q20). It goes in `docs/projects/let-em-loose/erosion-calibration.md` with the command that reproduces it, in slice 5's PR, and is then posted to Nano on card #704. Which PRs count as "human" is Q36; interim: report both sets and propose from the strict one.
- Slice 4 lives in `rusty_orch` as a `consolidate` module behind an opt-in `rusty_orch consolidate [--repo DIR] [--bbp CONFIG] [--execute]`, read-only plan by default like `maintain`. "Writes a `consolidate` intent" means orch opens a new claims task whose brief is the consolidate intent, through the host's existing `admin::open_claims_task`, with no origin header, `rules.toml` or host rule check (D55). That task's erosion profile enforces the D44 cleanup predicate whether or not ordinary limits are still report-only.
- The count leg counts accepted claims on claims tasks for the same repo, across tasks, since the last cleanup marker. Claims on consolidate tasks don't count. The marker is orch's write-ahead journal record of the last consolidate open or zero-floor skip. No new trigger fires while a consolidate task is open.
- With no approved limits (report-only), the half-limit leg can't fire, because D42 forbids inventing limits; only the count leg runs. How that leg is defined across two metrics, and what "cumulative erosion since the last cleanup" measures, is escalated to Nano (card #704 Open).
**Why.** These choices sit inside D42, D44, D45 and D55. They reuse the `maintain` opt-in pattern and the open path D55 keeps. Counting per repo matches D44's "since the last cleanup". A local git computation is not on the ask-first list.
**Rejected.** Building the half-limit leg on a guessed definition. Counting per task. Delivering calibration after the cleanup trigger.
**Tag.** [default] · remind-me: mem_2da162204bbf46b8a4020870babaadb5
**Key.** lel:704:cleanup-calibration-build-defaults
**Source.** Questions Q1–Q6 from the #704 slices 4–5 build thread, 2026-11-05; D42, D44, D45, D55, D88; card #704 Builds 4–5, Time box and Open; `rusty_orch` `src/maintenance.rs`; `rusty_bbp_host` `src/admin.rs` `open_claims_task`. Numbered D110 because open PR branches already use up to D109 (#1496). Its open question is Q36 because #1520 uses Q34–Q35.

## D111. #599 `rusty_orch lens record`: read-only calibration report command

**Decision.** Add a read-only subcommand, `rusty_orch lens record`, that prints one JSON line per lens: points, scored, pivotal and pivotal-with-ground-truth (D93's calibration report). It goes in a follow-up PR after #1520. Until then the record shows in each lens's context line (D92). The approval covers this one command only.
**Why.** D93 asks for a per-lens calibration report Nano can read, and no approved command fits it. A new public CLI command is on the ask-first list.
**Rejected.** The context line only, with no new command.
**Tag.** [stated] · remind-me: mem_55db68a49aa14242b83c4150dc738edf
**Key.** lel:599:lens-record-command
**Source.** Nano tapped option A, "Add lens record command", on decision card cmsg_014AqbZs58L565hMV2pFkCX524Ybpagn8gHAPAfimMrHys (thread cmsg_014AqbZs58L565hMV2pFkCX5Fiyuxpido5spNwMT4HHhuz), 2026-11-05T21:15:06Z (tap message cmsg_014AqbZs58L565hMV2pFkCX574JBwmkjmMnGTFTzf3n9MZ). Closes OPEN_QUESTIONS Q34.

## D112. #599 `claim_history` gains `min_authors`, golden results, evidence refs, reopen wakes and candidate provenance

**Decision.** One additive view change to `rusty_bbp::history`, shown by `bbp why`, in one follow-up PR after #1520. It changes neither the log nor the schema (like D77). It adds:
- `min_authors` on `Rule::AcceptLine` and `Rule::DropLine`;
- passed golden results;
- refs on evidence steps;
- on each reopen step, the items it woke;
- candidate steps;
- on each `Failing` step, the candidate its report tested.
The first three were approved first. The last three were added to Q35 after that card and approved on a second card. When the PR lands, all four of D92's interim limits end: golden truth is then tied to the candidate current at settlement and works on the `bbp why` path. Built in PR #1534. `Rule::AcceptLine` and `Rule::DropLine` carry the task's `min_authors`; evidence steps carry their refs as posted; status steps carry `woke`, the items moved into the new epoch as scoring, which is empty except on a reopen, and `holdout`, the report BBP's `holdout_truth` says speaks for the current code just after the change; `Failing` carries the candidate current when it fired; a `Candidate` step fires when a build candidate becomes current; and a `Report { report, candidate, passed, failed }` step records a final, non-error holdout report from a holdout candidate building the current code, under the task's holdout digest, on the current candidate's tested tree, using the engine's own `builds_current` and `on_tested_tree` checks. orch-lens takes golden truth only from the report a line settlement's status step names, doesn't read `Candidate` steps, requires these fields and refuses an older history (D92 interim limits, item 5) [default].
**Why.** It is view-only and closes every gap behind D92's interim limits in one change. Without the reopen wakes and candidate provenance, lines after a human reopen stay pivotal and golden truth can't be tied to the code current at settlement. It is a public API change, so it needed Nano's go-ahead.
**Rejected.** Only `min_authors`. No change, keeping the interim limits. Only the first three fields, keeping the interim limits for reopen wakes and golden provenance.
**Tag.** [stated] · remind-me: mem_2bc7a496ac8c4d8aa821bfa826891f85
**Key.** lel:599:history-track-record-fields
**Source.** Nano tapped option A, "All three fields", on decision card cmsg_014AqbZs58L565hMV2pFkCX5SMdL73WvySEECojiZphZ7g (thread cmsg_014AqbZs58L565hMV2pFkCX5Fiyuxpido5spNwMT4HHhuz), 2026-11-05T21:15:10Z (tap message cmsg_014AqbZs58L565hMV2pFkCX5HzE9svLMYjuftbZk7JHiYM). The card was posted 2026-11-05T18:20:06Z, before Q35's extension. The rest: Nano tapped option A, "Yes, same follow-up PR", on decision card cmsg_014AqbZs58L565hMV2pFkCX553uoAaCJ8FP2tp7oU1ibhQ ("Should the BBP history change also carry reopen wakes and candidate provenance?", same thread), 2026-11-05T21:35:55Z (tap message cmsg_014AqbZs58L565hMV2pFkCX5EJLCSPUm4HnqqKv3SmRqby). Closes OPEN_QUESTIONS Q35.

## D113. #704 slice 4: cleanup mode, consolidate inputs, split

**Decision.**
- **Cleanup mode.** D44's cleanup predicate is enforced by a new mode of the erosion bin: `erosion check --base COMMIT --cleanup`. It prints the same JSON line with mode `"cleanup"`. It exits 0 when `delta_concentration <= 0` and `delta_duplication <= 0` with at least one strictly negative, 1 when that fails, and 2 on a measure error. The host's `check_erosion_base` accepts `--cleanup` as a third exclusive mode, which takes no limits. `erosion_report_only` stays false for it, so the D88 ledger neither counts nor pauses it.
- **Consolidate inputs.** The consolidate open takes explicit files, as `bbp open` does: `--profiles`, `--roster`, `--claims` and `--holdout-profiles`/`--holdout-root`, plus `--repo`, `--repo-path` and `--work`. orch sets only the erosion profile's `--base`, and the pinned baseline through `bbp open --base`, to the head it measured. It refuses a profile set whose erosion profile is not in `--cleanup` mode. The brief is a fixed consolidate text. orch copies no other task's frozen set or holdout. Which holdouts a cleanup must keep green is Q37.
- **Split.** Slice 4a is the bin's `--cleanup` mode and host acceptance, with tests. Slice 4b is orch `consolidate`: the count leg and the zero-floor skip, a plan by default, and `--execute` opening through `bbp open --mode claims`.
- **Current levels.** For the zero-floor skip, orch runs `erosion check --base HEAD --report-only` in a clean checkout of HEAD and reads `concentration_bp.base` and `duplication_bp.base`. The bin gets no `levels` subcommand.
- **Repo identity.** A task's repo is `TaskOpened.repo`, the opaque string given to `bbp open --repo`. orch matches it exactly against its own `--repo` value, never against `--repo-path`.
**Why.** An extra mode in an in-repo bin adds to its argv without changing the BBP schema or any existing profile digest. It mirrors the existing modes and exit codes and keeps D82's exact-argv check. Explicit files match `bbp open` and avoid reusing a holdout written for another task's intent. Splitting the slice keeps each PR reviewable. The bin's base measurement already gives current levels.
**Rejected.** Copying the newest claims task's frozen set, holdout and roster. Enforcing cleanup through ordinary limits of 0 and 0, which would pass an unchanged candidate. A separate `levels` subcommand. Matching repos by path.
**Tag.** [default] · remind-me: mem_be0176f1b8094208ace97f73cbe425f0
**Key.** lel:704:cleanup-slice4-build-defaults
**Source.** Follow-up questions A–E from the #704 slice 4 build thread, 2026-11-05; D37, D44, D55, D82, D88, D110; `rusty_bbp_host` `src/profiles.rs` `check_erosion_base`, `src/bin/bbp.rs` `open`, `src/admin.rs` `open_claims_task`; `rusty_bbp` `src/event.rs` `TaskOpened`; `rusty_erosion` `src/main.rs`. Numbered D113 because main holds D110–D112. Its open question is Q37 because #1530 holds Q36.

## D114. #704 D44 cleanup half-limit leg: repo head vs last cleanup

**Decision.** D44's "cumulative erosion since the last cleanup reaches half the limit" is measured on the repo, not on claims. orch compares the current repo head with the base of the last cleanup, per metric. It writes the `consolidate` intent when either metric's change (concentration or duplication) reaches half that metric's approved limit. Human commits count too, not only accepted claims. The count leg (5 accepted claims, D44, D110) is unchanged. With no approved limits (report-only, D42) the half-limit leg still can't fire; it starts once limits are recorded (D115).
**Why.** Comparing the head with the last cleanup's base catches all drift, including work done outside claims.
**Rejected.** B: summing each accepted claim's erosion delta per metric, which misses work outside claims. C: leaving the leg undefined until Q20.
**Tag.** [stated] · remind-me: mem_fa9c239378ce45ec8e915338f5b3803c
**Key.** lel:704:cleanup-half-limit-measure
**Source.** Nano tapped option A "Repo head vs last cleanup" ("Fire when either metric's change since the last cleanup's base reaches half that metric's approved limit. Human commits count too.") on decision card `cmsg_014AqbZs58L565hMV2pFkCX54vFUN7KN9gHbTjLFBEB4an` ("How should erosion cleanups count “half the limit” across the two metrics?") in the #704 build thread, 2026-11-06T00:58:51Z. Settles the leg D110 left escalated (card #704 Open). Numbered D114 because this branch holds D113 and main holds D112.

## D115. #704 approved erosion limits: a human-only host record

**Decision.** Once report-only ends, approved erosion limits are only those recorded by a human command: a human-only host record of Nano's approved limits. A claims open whose erosion profile enforces limits must use exactly the recorded numbers, or it is refused; an enforcing open with no record is refused too. This resolves Q20 (option b) and replaces D88's interim "enforcing opens are unchanged".
**Why.** D42's "don't invent limits" holds only if an agent opening a task can't pick the numbers, as with D37's calibrate-then-Nano-approves.
**Rejected.** Treating any limits in the task's profile as approved: whoever opens the task writes the limits, and nothing checks them.
**Tag.** [stated] · remind-me: mem_69f9310316bf4c9693a3ab8dc1235db9
**Key.** lel:704:approved-erosion-limits-record
**Source.** Nano tapped option A "Recorded approved limits" ("Only a human command records your approved limits. A task that enforces limits must use exactly those numbers, or it is refused.") on decision card `cmsg_014AqbZs58L565hMV2pFkCX5UNTzdY4w4xdKPk1naZzrRp` ("Decide what counts as approved erosion limits once report-only ends") in the #704 build thread, 2026-11-06T00:58:58Z. OPEN_QUESTIONS Q20; D42, D88. Numbered D115 after D114.

## D116. A GUI shows the LEL stage strip as a derived read-only display and the product intent as a read-only brief

**Decision.** (1) A GUI's 5-stage strip (Intent, Skeletons, Under attack, Shadow run, Living app) is a derived, read-only display the GUI computes from claim and evidence facts. BBP and orch gain no stage field. (2) The shared product-intent layer is out of scope: the GUI shows the task brief read-only, and intent versioning stays on #598.
**Why.** D1, D9 and D27 say there is no stage state machine, so a derived view keeps them intact and needs no ask-first change. #598 already holds intent versioning and nothing is designed.
**Rejected.** A real product-level stage field in orch/BBP (reopens D1/D9). A structured, versioned, GUI-editable product-intent object now.
**Tag.** [stated] · remind-me: mem_28731854176542ec9a596164bb9ef8a9 (written by the rusty_term design expert; records Nano's AskUserQuestion answers, 2026-11-04; it is not LEL-tagged)
**Key.** lel:general:gui-stage-strip-derived-intent-readonly
**Source.** Nano via AskUserQuestion, 2026-11-04, relayed by the coordinator and verified in mem_28731854176542ec9a596164bb9ef8a9. Asked in the LEL full-app SVG review (README § Full-application interface, D1, D9, D27, D35, #598). Numbered D116 (first written as D83 on PR #1510) because main assigned D83 to #599 and holds D84–D115; its questions are Q38–Q43 for the same reason.

## D117. #704 `rusty_orch consolidate`: public subcommand approved as built in PR #1539

**Decision.** Add the public subcommand `rusty_orch consolidate --dir BBP --repo NAME --repo-path DIR [--erosion-bin BIN] [--execute ...]` as built in PR #1539 (#704 slice 4b). It prints a read-only JSON plan by default; `--execute` opens the D44 cleanup task through `bbp open --mode claims` with the explicit inputs D113 lists. The approval covers this one command only, as D111 did for `lens record`.
**Why.** A new public CLI command is on the ask-first list. D110 and D113 sketched it only as `[default]` build detail, and D58 doesn't list it, so #1539 was held until Nano approved it.
**Rejected.** Keeping #1539 unmerged until the command was redesigned or folded into an existing approved command.
**Tag.** [stated] · remind-me: mem_8f133032fecd47309bfe12f509c99e1f
**Key.** lel:704:consolidate-command
**Source.** Nano, "Merge #1539", in the rusty-mill project chat, message `cmsg_01Y8j3ihrYW8jedySti37M9c5Rt2WYjUHub7YUaW8eVWzN`, 2026-11-06T11:17:42Z, replying to `cmsg_01Y8j3ihrYW8jedySti37M9cGghHU2QCamzntkSrJXcLYB` ("Should I merge #1539 as built?", which named the new public command `rusty_orch consolidate`). That is option a of the expert's escalation (approve this one command as built). D58, D110, D111, D113.

## D118. #704 D115/D114 build: the limits record, its command, the open check and orch's half-limit leg

**Decision.**
- **Human-only.** As with D37's golden `SIGNOFF`, "human-only" means only a dedicated host CLI subcommand writes the record, and the record sits in the host data dir, outside every sandbox and the Agent API. No `admin` library function, MCP tool or orch code path writes it. Each record carries a required `--source`: an attributable reference to Nano's approval (decision card or thread message id, card comment, or a GitHub comment by `baileyrd`). The host doesn't verify the reference, prompt on a TTY or check a signature. Like D37's golden sets, this records an attestation and doesn't authenticate who wrote it: anyone who can run host commands as the operator can write a record, just as they can run `bbp human` or rewrite task logs (D88). Nano approved this trust model and both commands as built (D119).
- **Command and record.** `bbp erosion approve --dir D --concentration-bp N --duplication-bp M --source REF [--as WHO]` (N, M non-negative integers; REF non-empty). It appends one JSON line `{"at_ms","concentration_bp","duplication_bp","by","source"}` to the append-only `<dir>/erosion/limits.log` while holding an exclusive lock on `limits.log` itself (`src/erosion_limits.rs`). The newest line wins, and a later approval replaces an earlier one only for opens after it. If any line is malformed, enforcing opens are refused, so a bad record fails closed. `bbp erosion limits --dir D` prints the newest record as JSON, or `null`.
- **Open check.** In `open_claims_task`, a profile set whose erosion profile enforces (both `--max-*-bp`) is refused with `bad_claims_config` and the detail `erosion: ...` when there is no record, or when its limits differ from the newest record. Report-only, `--cleanup` and `"off"` are not checked. There is no new BBP code and no schema bump. D115 is Nano's approval of this behaviour, so no separate D25 design approval is needed; review and merge gates still apply.
- **orch half-limit leg (D114), not built in PR #1543.** A default for a later PR, which will also change `rusty_orch consolidate` (on main since #1539; remind-me `lel:704:half-limit-leg-build-details` holds that slice's finer defaults). `rusty_orch consolidate` reads the limits through `bbp erosion limits` (its runner and `--bbp-bin`, default `bbp`), never by parsing the file itself. The journal gets a serde-default field `last_base: {commit, concentration_bp, duplication_bp}`. It is set when an open settles (using the levels measured for that open) and on a zero-floor skip, the same events that move D110's marker. When limits are recorded but the journal has no `last_base` yet, the first `--execute` run stores HEAD's levels as the start and does not fire. The leg fires when `2 * (head - last_base) >= limit` for either metric (integer arithmetic, no rounding). With no record, the leg is reported as inactive and only the count leg runs.
**Why.** The D37 golden sign-off model and D88's host-ledger trust boundary are already accepted. Reusing `bad_claims_config` avoids a BBP schema change. Keeping the record's only parser in the host crate keeps orch from depending on the file format. A serde-default journal field reads existing journals unchanged.
**Rejected.** A TTY confirmation, which an operator-side agent with a pty passes anyway. A cryptographic signer, which D37 keeps out of the v0 contract and which would need Nano to hold a key. orch reading `limits.log` directly. Firing the leg against an implicit zero base before the first cleanup.
**Tag.** [default] · remind-me: mem_2f2f02f97ac4454b8886064d4e814fa8
**Key.** lel:704:approved-limits-record-build-defaults
**Source.** Builder questions 1–4 from the #704 D115 build slice, 2026-11-06; D37, D88, D110, D113, D114, D115; addendum § Golden sets; `rusty_bbp_host` `src/admin.rs` `open_claims_task`, `src/erosion_window.rs`, `src/golden.rs`, `src/erosion_limits.rs`; `rusty_orch` `crates/rusty_orch/src/consolidate.rs` (on main from PR #1539). Built in PR #1543 except the orch half-limit leg. Numbered D118 because main holds D117 (PR #1542); first written as D117.

## D119. #704 `bbp erosion approve` and `bbp erosion limits`: both commands and their trust model approved as built in PR #1543

**Decision.** Add the two public host subcommands as built in PR #1543 (D118): `bbp erosion approve --dir D --concentration-bp N --duplication-bp M --source REF [--as WHO]`, which records Nano's approved limits, and `bbp erosion limits --dir D`, which prints the newest record as JSON, or `null`. Accept their trust model: any process running `bbp` as the operator can record limits, and the `--source` reference to Nano's approval is required but not checked. This is the same model as D37's golden sign-off, and every record names its approval, so it can be audited. The approval covers these two commands only, as D111 and D117 did.
**Why.** D115 approved the behaviour (a human-only host record that enforcing opens must match) but not a second new public command or a "human-only" that is an unchecked attestation. A new public CLI command is on the ask-first list, so #1543 was held for Nano.
**Rejected.** Option 2: approve only the record command, drop `limits`, and have later orch work read the record another way. Option 3: hold #1543 and make limits a committed file Nano reviews in a PR.
**Tag.** [stated] · remind-me: mem_3af56d3beda444f0b68cecbad92b12f4
**Key.** lel:704:erosion-limits-commands-trust
**Source.** Nano, "1, approve as built", in the rusty-mill project chat, message `cmsg_01Y8j3ihrYW8jedySti37M9cH5a9PiPyhKBCrdwb9eatkm`, 2026-11-06T14:20:02Z, replying to `cmsg_01Y8j3ihrYW8jedySti37M9cEocaiXtqjs3qXh2GXqe2c2` (14:15:18Z), which asked for his call on #1543's second new command (`bbp erosion limits`) and its unchecked source. That is option a of the expert's escalation (approve both as built). D37, D111, D115, D117, D118.


## D120. #704 slice 4d: half-limit leg firing rule, measuring, `--bbp-bin` and pending base

**Decision.** Refines D118's orch half-limit leg (D114):
- **Firing rule.** Per metric, `change = head - last_base`. The leg fires when, for either metric, `change > 0 && 2 * change >= limit` (integer arithmetic). A zero or negative change never fires it. For limits of 1 bp or more this is the same as D118's literal rule.
- **Measuring.** When limits are recorded, every run measures HEAD (one `erosion check --report-only`) to evaluate the leg, even when the count leg isn't due. With no record, nothing is measured and the run keeps today's count-only wait.
- **`--bbp-bin`.** A top-level option in both plan and `--execute` modes, default `bbp`. Plan mode runs only the read-only `bbp erosion limits --dir D`.
- **Pending base.** The journal's `pending.base` becomes `{commit, concentration_bp, duplication_bp}`, so settling an open sets `last_base` from the levels measured for it. No compatibility shim: slice 4b's journal format isn't on main.
**Why.** D44 and D114 fire on cumulative *erosion*: a change that is zero or an improvement isn't erosion. Read literally, D118 with a 0 bp limit would reopen a cleanup on every run once the last one closed. Measuring is a local git computation with no provider calls. orch still reads limits only through the host CLI (D118). The journal format hasn't shipped.
**Rejected.** D118's literal `2 * change >= limit` with no sign check. Measuring HEAD on every run when no limits are recorded. Keeping `--bbp-bin` `--execute`-only, which leaves plan mode unable to report the leg.
**Tag.** [default] · remind-me: mem_23a36220effe41ffbc6f50f5fe6f6cdc
**Key.** lel:704:half-limit-leg-build-details
**Source.** Builder questions 1–4 from the #704 slice 4d build, 2026-11-06; D44, D110, D114, D118; `rusty_orch` `src/consolidate.rs` (branch `slice4d`). Numbered D120 after D119.

## D121. #704 slice 4d: `rusty_orch consolidate` half-limit leg changes approved as built in PR #1544

**Decision.** Accept the changes PR #1544 (#704 slice 4d, D114, D118, D120; ADR 0024) makes to the public `rusty_orch consolidate` command, as built: `--bbp-bin` now works in plan mode as well as with `--execute`; the JSON report gains four fields, `trigger`, `half`, `limits` and `last_base`; and plan runs now call the read-only `bbp erosion limits --dir D`. The approval covers these changes to this one command only, as D117 and D119 did.
**Why.** D117 approved `rusty_orch consolidate` as built in PR #1539. Changing a public command's flags and its JSON output is a public API change, on the ask-first list, and D120 set these details only as `[default]` build detail, so #1544 was held for Nano.
**Rejected.** Holding #1544 until the leg was redesigned, or keeping `--bbp-bin` `--execute`-only, which D120 already rejected because plan mode could not report the leg.
**Tag.** [stated] · remind-me: pending
**Key.** lel:704:consolidate-half-limit-leg-approval
**Source.** Nano, "Merge both", in the rusty-mill project chat, message `cmsg_01Y8j3ihrYW8jedySti37M9c5BJB8MJVcpTVXKHfp9P2zP`, 2026-11-06T15:47:26Z, replying to `cmsg_01Y8j3ihrYW8jedySti37M9cGcSaVAgBosLz316zUmS6k2` (15:14:33Z), which named these changes to `rusty_orch consolidate` and recommended merging #1544 (its other PR, rusty-remind-me #376, is not a Let Em Loose item). PR #1544 merged through the merge queue on 2026-11-06, merge commit `44cd63c7`. D114, D117, D118, D119, D120; `rusty_orch` `crates/rusty_orch/src/consolidate.rs`, `docs/adr/0024-consolidate-half-limit-leg.md`. Numbered D121 after D120.

## D122. Mill Board `external_refs`: observation-only references for non-Orch execution, approved in principle

**Decision.** Mill Board cards may carry observation-only `external_refs` for Codex Cloud and other execution that does not run under Orch (shape proposed: provider, ref, url, observed_at, state). Rusty Orch stays the execution authority, and `ExecutionLink` (written only by Orch) is unchanged. Mill Board must not use external observations to dispatch, retry, lease, fence or resume workers. This is approval in principle only. Before implementation, the schema and API contract must be finalized, covering validation, scoped authorization, idempotency, stale-observation handling, compatibility, retention and rollback. The S5 implementation needs its own design approval (D25) before any code, and the ask-first gates for the card schema and MCP API change still apply to that design.
**Why.** In production 0 of 1,425 cards have `execution` set, and about 63 cards record Codex Cloud thread and turn ids only in comments, so reconciling the Board, GitHub and cloud workers is hard. A pointer-only field fixes that without building a second orchestration engine inside Mill Board, which keeps D20/D104 (orch is the only executor) and the boundary in `rusty_orch/ARCHITECTURE.md` § Factory execution boundary.
**Rejected.** Keeping cloud execution ids in comments only. Requiring these workers to run under Orch so they get a real `ExecutionLink`.
**Tag.** [stated] · remind-me: mem_61e819e5a00743a3b802546c4e6f171b
**Key.** lel:general:mill-board-external-refs-observation-only
**Source.** Nano, Mill_Board project thread, message `cmsg_017MoLbtrGAAcyE1PVPZXuN6FBsfep5KMARhZchV2QDExC`, 2026-11-10T16:06:48Z ("Approve S5 option A in principle. Use observation-only `external_refs` for Codex Cloud and other non-Orch execution references. Preserve Rusty Orch as the execution authority. ..."), answering the expert's escalation from the Mill Board retrieval and execution-state scalability assessment. D20, D104, D25; `crates/apps/rusty_orch/ARCHITECTURE.md`. Numbered D122 after D121.  Design card: #1432 (S5, under #19); its design defaults are D123.

## D123. #1432 S5 design defaults: ADR location, providers, capability, summary flags, card_take

**Decision.** Inside D122, the #1432 design uses these defaults. (1) The design is the board ADR `crates/apps/rusty_mill_board/docs/adr/0006-external-execution-refs.md`, committed in its first draft PR; this pack points to it from D122 and here rather than keeping a second copy. (2) `provider` is a fixed set (`codex-cloud`, `github-pr`, `github-actions`) that never includes `orch` or `bbp`. Refs may sit next to an `ExecutionLink`, because a link can bind after refs exist and nothing reads refs. (3) `card_execution_observe` reuses the Build capability plus project scope, the same as `card_execution_link`; no new capability. (4) ~~Summaries keep `has_execution` meaning an `ExecutionLink` only, and add a separate `has_external_refs`; never one flag for both.~~ Superseded by D126 (Nano, 2026-11-12): summaries carry neither flag; readers who need an `ExecutionLink` or refs call `card_get`. One flag for both stays rejected. (5) `card_take` never skips, reorders or refuses a card because of its refs; the taken card carries `external_refs` as `card_get` does, with no extra take-time warning field.
**Why.** D122 makes Orch the only execution authority and forbids dispatch from observations, and `card_take` choosing a card is dispatch. One flag for link and refs would let a reader mistake an observation for an Orch execution. Reusing Build and the existing file layout adds nothing that needs an ask-first gate. A board ADR in the repo meets D94's purpose, which is that designs survive between sessions.
**Rejected.** A copy of the design under `docs/projects/let-em-loose/`. `orch` or `bbp` providers. A new `observe` capability, which changes roles and the API, so it would go to Nano. A single `has_execution` covering both. Skipping a card whose ref says `running`.
**Tag.** [default] · remind-me: mem_312ce716599d4b89aec9c5fec11d0b73
**Key.** lel:1432:external-refs-design-defaults
**Source.** let-em-loose-expert, answering the #1432 design session, 2026-11-11. D122, D94, D25, D20/D104; `crates/apps/rusty_orch/ARCHITECTURE.md` § Factory execution boundary; `crates/apps/rusty_mill_board/src/board.rs` (Build check on the execution ops). The whole design, with these defaults, still goes to Nano for approval under D25 before any code. Numbered D123 after D122.

## D124. #1432 S5 external refs design (ADR-0006) approved as written for implementation

**Decision.** The #1432 S5 design, ADR-0006 `crates/apps/rusty_mill_board/docs/adr/0006-external-execution-refs.md` in draft PR #1618, is approved as written for implementation, with the D123 defaults. This is the D25 design approval, and it clears the design's ask-first items: the card schema field `externalRefs` and the new MCP and HTTP op `card_execution_observe`. The work is built as two implementation cards: PR 1 keeps unknown board-document fields, then PR 2 adds external refs, each through review and CI. The approval settles what to build, not merging: review and merge gates still apply.
**Why.** D122 approved observation-only `external_refs` in principle and required the schema and API contract to be finalized and separately approved before code. ADR-0006 covers the points D122 listed (validation, scoped authorization, idempotency, stale observations, compatibility, retention, rollback), keeps Orch the only executor (D20/D104), and its two-PR order keeps rollback lossless.
**Rejected.** Approving with changes (revising ADR-0006 in PR #1618 before any code), and holding the design PR as a draft with nothing built; both were options on the same card.
**Tag.** [stated] · remind-me: mem_b512d055f0f3463aaa8068bec48916c5
**Key.** lel:1432:external-refs-design-approved
**Source.** Nano tapped "Approve as written" on decision card `cmsg_017MoLbtrGAAcyE1PVPZXuN6LV2exssuE5oC7WWqu8rWaa` ("Approve the S5 external refs design in PR 1618 for implementation?"; option: "I create the two implementation cards and build PR 1 (keep unknown doc fields), then PR 2 (external refs), each through review and CI."), decide event `cmsg_017MoLbtrGAAcyE1PVPZXuN64ukBebuUh4oWNpEUyf7mgw`, 2026-11-11T23:48:48Z, Mill_Board project thread. Confirms D122 and D123. D25, D20, D104. Numbered D124 after D123. D123 item (4), the summary flags, was later dropped by Nano: see D126.

## D125. #1432 S5 clarifications: `unknown` refs not evictable, S5a document readback, refs on the domain `Card`

**Decision.** Inside D124 (ADR-0006), three clarifications. (1) A ref in state `unknown` counts as not evictable, the same as a live ref, because the observer could not tell. The ninth ref replaces the terminal ref (`succeeded`, `failed`, `cancelled`) with the oldest `observed_at_ms`, and is refused if no ref is terminal. (2) S5a keeps unknown board-document fields by reading the stored document back before each rewrite. (3) In S5b, `external_refs` sits on the domain `Card` the same way `execution` does. This entry does not settle the summary flags in D123 item (4); that question went to Nano after the PR #1618 review.
**Why.** ADR-0006 defines `unknown` as neither live nor terminal and only says a live observation is never evicted. Refusing is the conservative reading: an observation that may still be running is never dropped, and the rule can be relaxed later. Readback and the domain `Card` placement follow the existing `execution` pattern and are implementation detail inside the approved design.
**Rejected.** Evicting `unknown` refs like terminal ones, which could drop a ref for work that is still running.
**Tag.** [default] · remind-me: mem_fbced0cfdbde43ee89a9f08dc4da4ef2
**Key.** lel:1432:external-refs-unknown-eviction-and-doc-preservation
**Source.** let-em-loose-expert, answering the PR #1618 review follow-up (branch `claude/project-thread-ofbftl`, head 85e0c449), 2026-11-12. ADR-0006 `crates/apps/rusty_mill_board/docs/adr/0006-external-execution-refs.md` (state table, ninth-ref rule); D124, D123. Numbered D125 after D124.

## D126. #1432 S5: card summaries drop `has_execution` and `has_external_refs` (supersedes D123 item 4)

**Decision.** Card summaries gain neither `has_execution` nor `has_external_refs`. A reader that needs a card's `ExecutionLink` or its external refs calls `card_get` (or uses the full `board_list` view), which already carry them. This replaces D123 item (4) only; the rest of D123 and D124's approval of ADR-0006 stand, narrowed by this change.
**Why.** Under S1, card summaries are built from task metadata and never read the board documents, so neither flag can be computed. The PR #1618 review found this after D124's approval. Nothing uses the flags today, so dropping them is the smallest change and only narrows what Nano approved.
**Rejected.** Keeping the flags as two reserved task tags kept in step with each card's document, which needs a second write per observation that can be partly saved, plus a new reserved-tag rule. Keeping them by reading every board document for summaries, which undoes the S1 speedup. A single flag for link and refs stays rejected (D123).
**Tag.** [stated] · remind-me: mem_a077a68ee1884f3ab39ac805e39850dc
**Key.** lel:1432:external-refs-summary-flags-dropped
**Source.** Nano chose option A, "Drop both flags", on decision card `cmsg_017MoLbtrGAAcyE1PVPZXuN62KVkvMfLiGbUKg62y2EiuZ` ("Drop the two summary flags from the external refs design?"), 2026-11-12T00:13:55Z, Mill_Board project thread `cmsg_017MoLbtrGAAcyE1PVPZXuN6Ek2MsYp9T23hpHFtsj2DWp`, answering the expert's escalation from the PR #1618 review (D125). Supersedes D123 item (4); narrows D124. ADR-0006 `crates/apps/rusty_mill_board/docs/adr/0006-external-execution-refs.md` still lists the flags and needs the matching edit in PR #1618. Numbered D126 after D125.

## D127. Design freeze: no new Let Em Loose design until its first run

**Decision.** Let Em Loose is under a design freeze until its first run. No new design is added to the project until then; work goes into building and running what is already approved. This is a scope rule and changes no existing design or decision.
**Why.** It is the project's own rule: build the slice before designing more.
**Rejected.** Continuing to add designs before the first run.
**Lifted by D164 (2026-11-18): smoke-7 is the first run under D143.**
**Tag.** [stated] · remind-me: mem_1bae9f1358544fc3a517998b983b896a
**Key.** lel:general:design-freeze-until-first-run
**Meaning amended by D143 (2026-11-17): the first run is a clean #1166 pass.**
**Source.** Nano, Millwright project thread message `cmsg_01632CBKCXsWe6RyFWvE9dovLW5oB3NEACWHuvMnsptmYP`, 2026-11-12T00:34:16Z: "Let Em Loose is under a design freeze until its first run. Add no design there." Answers `docs/projects/millwright/QUESTIONS.md` L9. Numbered D127 after D126.

## D128. M1 committed: #758 items 1-3, #1123, #1124, #1166 to Ready; #1092 waits for the BaileyAi host; #754 out

**Decision.** Let Em Loose's first milestone (M1) is committed. #758 (items 1-3 only), #1123, #1124 and #1166 go to Ready. #1092 (deploy layout) follows only once Nano confirms the BaileyAi host (Millwright L2). #754 (the MS-01 probe) leaves M1. #758 item 4 (the new Survey and Intent lenses) moves to its own card for after the first run. "Go" in the same message means go on Millwright L0. It is not read as Millwright L2: it does not authorise deploying on BaileyAi. Deploying stays ask-first, so #1092 stays in Backlog until Nano answers L2. That reading is the caller's, recorded here at its request; Nano's words do not mention L2.
**Why.** It is the smallest card set that reaches the first run, which the design freeze (D127) puts ahead of any new design. New lenses are new design, so they wait. Deploying on BaileyAi is ask-first and the escalation kept it as a separate question (L2), so a "Go" on L0 doesn't answer it.
**Rejected.** The other L1 options put to Nano. Reading "Go" as L2 approval to deploy.
**Tag.** [stated] · remind-me: mem_0ccb1eaa4d394c5c98ac572bbb8a8adc
**Key.** lel:general:m1-commit-cards
**Source.** Nano, Mill thread message `cmsg_01632CBKCXsWe6RyFWvE9dov81m5TvtNmj43NpXMCV23tc`, 2026-11-12T19:22:57Z, project thread `cmsg_01632CBKCXsWe6RyFWvE9dov5LxGS7LhnBwjYdXbAXf7nm`, verbatim: "Go, a, a, a". "Go" answers Millwright L0 and the first "a" answers L1, option a, as the caller put it to Nano from the expert's escalation earlier on 2026-11-12. D127. The board moves are the caller's; this entry moves no card. Numbered D128 after D127.

## D129. Lost designs not needed for M1; #1402 builder-session rebuild waits until after the first run

**Decision.** M1 needs neither lost design, 598-gaps-design.md or 600-builder-session-design.md. For #598 the gaps design is covered by `598-build/PLAN.md` and D86, which stand as the build basis. #1402 (rebuilding the builder-session design) waits until after the first run. "Lost designs rebuilt" drops from Millwright L0's done-when. This closes OPEN_QUESTIONS Q16 and defers Q44's rebuild to #1402.
**Why.** No copy of either file exists. M1 can run on the approved decisions (D59, D62, D63–D66, D86, D104), and rebuilding a design before the first run cuts against the design freeze (D127).
**Rejected.** Rebuilding either design before M1. Holding M1 until a copy turns up.
**Tag.** [stated] · remind-me: mem_46ee7dd7b8b942a3a62d5edc4a1b7fdd
**Key.** lel:general:lost-designs-not-needed-for-m1
**Source.** Nano, Mill thread message `cmsg_01632CBKCXsWe6RyFWvE9dov81m5TvtNmj43NpXMCV23tc`, 2026-11-12T19:22:57Z, project thread `cmsg_01632CBKCXsWe6RyFWvE9dov5LxGS7LhnBwjYdXbAXf7nm`, verbatim: "Go, a, a, a". The second "a" answers Millwright L7, option a. D86, D127; OPEN_QUESTIONS Q16, Q44. Numbered D129 after D128.

## D130. M1 design steps approved as one batch of runbooks and config (changes D25 for M1)

**Decision.** M1's design steps are approved as one batch of runbooks and config: #1092 deploy layout, #1123 prompts and model bindings, #1124 spend report and #1166 smoke-run plan. They count as runbooks and config, not new design under D127. This changes D25 (design first on every card) for M1 only: these four cards need no separate per-card design approval before work starts. It approves no ask-first item. Deploying on BaileyAi still waits for Millwright L2 (D128). Paid model calls, schema or API changes and the other ask-first items still go to Nano. Review and merge gates are unchanged.
**Why.** These steps run what is already approved. Treating each one as a new design would stall M1 under the freeze (D127), and one batch approval keeps Nano's sign-off without a design per card.
**Rejected.** Per-card D25 design approval for each M1 step. Treating them as new design under D127.
**Tag.** [stated] · remind-me: mem_970ab68163f14d498f99ddf976739c5f
**Key.** lel:general:m1-design-steps-batch-approved
**Source.** Nano, Mill thread message `cmsg_01632CBKCXsWe6RyFWvE9dov81m5TvtNmj43NpXMCV23tc`, 2026-11-12T19:22:57Z, project thread `cmsg_01632CBKCXsWe6RyFWvE9dov5LxGS7LhnBwjYdXbAXf7nm`, verbatim: "Go, a, a, a". The third "a" answers Millwright L8, option a. Changes D25 for M1; D127, D128. Numbered D130 after D129.

## D131. Deploy on BaileyAi authorised for M1 (protocol host, orch, Mill Board inbox); BaileyAi confirmed as host; #1092 released

**Decision.** Nano authorised deploying the protocol (BBP) host, orch and the Mill Board inbox on BaileyAi, and confirmed BaileyAi as the host (Millwright L2). This confirms D53 and lifts the D128 hold on #1092 (deploy layout). The MS-01 probe #754 stays out of M1 unless BaileyAi turns out to lack headroom. Nano also reported moving #758, #1123, #1124 and #1166 from Backlog to Ready (D128's gate); the Millwright thread agent then reported all four in Ready. #1092's dependency link on #754 still has to be removed on the board.
**Why.** Deploying on BaileyAi is ask-first (D128); this is Nano's answer, and BaileyAi is where D53 already put everything.
**Rejected.** MS-01 probe #754 as a precondition for M1.
**Tag.** [stated] · remind-me: mem_1592b43423844f33b090418ac5b6c46d
**Key.** lel:general:m1-baileyai-deploy-authorised
**Source.** Nano, Millwright project thread message `cmsg_01632CBKCXsWe6RyFWvE9dovEkaSZSapKW11x6su2fCt41`, 2026-11-13T23:27:31Z, project thread `cmsg_01632CBKCXsWe6RyFWvE9dov5LxGS7LhnBwjYdXbAXf7nm`, verbatim: "1. Done 2. Yes BaileyAi". Answers Millwright L2. Confirms D53; releases D128's hold; D127, D130. Not lifted: #1092's design is approved only as D130's batch; work on Nano's machines goes as a paste-ready prompt (D94); paid model calls, schema or API changes and the other ask-first items still go to Nano; review and merge gates unchanged. Numbered D131 after D130.

## D132. #1092: Mill Board runs as its own user (`mill-board`) on BaileyAi, reaching `bbp` through a narrow sudo rule

**Decision.** On BaileyAi Mill Board runs as its own system user `mill-board`, not `orch-runner` and not `baileyrd`. Its state and `board.env` live in `/var/lib/mill-board` (mill-board 0700, `board.env` 0600), so `orch-runner` and the Claude harness running as it cannot read `RUSTY_TICK_TOKEN` or the board's agent tokens. `/srv/lel/bbp` and `master` stay `orch-runner` 0700/0600. The inbox reaches `bbp` through a root-owned wrapper `/usr/local/libexec/mill-board-bbp` (`exec sudo -n -u orch-runner /usr/local/libexec/mill-board-bbp-guard "$@"`) set as `MILL_BOARD_BBP_BIN`. The sudoers rule allows only that guard as `orch-runner`, never `bbp` with an argument glob: `bbp` keeps the last of a repeated flag, so a glob rule would let a second `--dir` point anywhere. The guard admits only `inbox` or `human`, requires `--dir /srv/lel/bbp` as given by `bbp_cli.rs`, refuses any further `--dir`, and execs `bbp` (script in `1092-deploy-layout.md`). The unit drops `NoNewPrivileges=true` (sudo needs setuid) and keeps `/srv/lel/bbp` in `ReadWritePaths`.
**Why.** Nano concurred that the board should not share `orch-runner` with the harness. The sudo rule keeps the master secret owner-only and every BBP write owned by `orch-runner`, and the guard limits the board to the two inbox verbs on one directory (a later `--dir` is refused, not just shadowed). `bbp_cli.rs` runs `<bin> inbox|human --dir <root> ...`, so the wrapper and guard need no code change. Review on #1763 (2026-11-17) found the first version, a glob rule on `bbp` itself, allowed a second `--dir`.
**Rejected.** a) `orch-runner` (Nano's first tap, superseded): the host-side Claude harness could read the board's tokens. Group-sharing `/srv/lel/bbp` with `master` 0640: `bbp` would accept it (`master::load` only reads), but it gives the board the key to every execution token, needs group-writable log files against the host's owner-only contract (`write_private`, 0700 dirs), and mixes file owners in the log directory. Keeping `baileyrd`: that is Nano's login, not a user of the board's own.
**Tag.** [stated] (own user) · [default] (name `mill-board`, sudo mechanism) · remind-me: mem_3551f80a018b47b7ae4c7055920fffe6
**Key.** lel:1092:board-runs-as-own-user (was lel:1092:board-runs-as-orch-runner)
**Source.** Nano, Millwright/coordinator chat `cmsg_01Y8j3ihrYW8jedySti37M9cTgXqQZPe3wekboPb1XGTKf`, 2026-11-16T19:17:15Z, verbatim "1. Concur", answering `cmsg_01Y8j3ihrYW8jedySti37M9cRTcDaiDypSf34EAPPbLppW` ("should Mill Board run as the orch-runner user? That would let the Claude harness read the board's tokens. I'd give Mill Board its own user."). Supersedes his tap on "a) orch-runner", 2026-11-16T16:15:00Z, card `cmsg_01632CBKCXsWe6RyFWvE9dovUsbPrkpu7L7hajGhXCVDa8` in thread `cmsg_01632CBKCXsWe6RyFWvE9dovKYDoFmtvXi6TAYDxoS9Gmq` (remind-me mem_056ed8754777410b9abf716a13542a80, now superseded). The user name and mechanism are the expert's defaults, 2026-11-17. Amended in place because D132 has not merged. Design in `1092-deploy-layout.md` (PR #1744). Within D130 and D131.

## D133. Packs load lazily; a role is defined by its lens; the project expert becomes a domain knowledge pack

**Decision.** Nano's direction, in his words: lens packs, skill packs and the rest are lazy-loaded. A role is defined by its lens. The project expert goes away and a project domain knowledge pack replaces it. Skill packs decide which packs load for a role: its domain pack, its lens pack, and skill packs matched to its traits, such as Rust. Ai Env Manager catalogs the packs. He gave no timing, format, location or build order, so this is direction, not a build instruction.
**Reading (the caller's and the expert's, not Nano's words).**
1. It is the design basis for #723 (role + overlay + knowledge composition). Under D127 that design waits until after the first run, and nothing is built from this yet.
2. #1123 (v0 flat lens prompts, `1123-lens-prompts.md`) does not change for M1. Each `lenses/<id>.md` is a flat file orch injects verbatim (ADR-0021), and it stays valid as a future "lens pack" once a catalog exists. orch needs no resolver for M1. The factory `roles/_protocol.md` § Loading context (protocol, role, overlay, then only listed knowledge) is a precedent for lazy loading, but its roles are workflow roles, not lenses. How the two relate is #723 design.
3. "Project expert replaced by a domain pack" does not retire `let-em-loose-expert` or the CLAUDE.md experts table now. The expert stays the answerer until a domain pack exists and Nano confirms the swap (open Q47). This is the expert's reading.
4. It extends, and does not conflict with, the 2026-11-16 morning voice decision that skill packs are lazy-loaded, with a manifest and thin loader (remind-me `mem_7634e492a3cf428b8fd9732c87deba65`, `mem_362db0e220974f16b808cf1fa20530d5`). The new part is that the lens defines the role and a domain pack replaces the expert.
5. Touchpoint for Ai Env Manager (its design belongs to its own expert): it catalogs the packs, and its manifest generation would have to say which lens, domain and trait packs a role loads. Where the pack files live is open (Q46).
**Why.** It keeps the board model (roles as lenses, D8-style critic lenses) as the one definition of a role, and replaces a hand-written expert agent with data that a loader can attach on demand.
**Rejected.** Reading it as a request to change #1123 or start #723 now (D127). Reading it as retiring the expert today.
**Tag.** [stated] for the quoted direction; items 1-5 are readings · remind-me: mem_e0d4d0e7937a4adbaeaab4a7788e5f50
**Key.** lel:general:packs-lazy-loaded-lens-defines-role
**Source.** Nano, Millwright project thread message `cmsg_01632CBKCXsWe6RyFWvE9dovG75zPmnNVZB8k4NUGqW9h4`, 2026-11-16T16:53:53Z, verbatim: "So Lens, etc, Skill packs should be Lazy-loaded. A role is defined by the lens. The project expert goes away and is replaced by a project domain knowledge pack. Skill packs determines which packs load: its domain pack, lens pack, plus skill packs matched to its traits, such as Rust. Ai Env Manager catalogs the packs." Relates to D127, D130, #723, #1123, D19 (Factory is source of truth). Numbered D133 after D132.

## D134. #1124: no paid runs for now; the first smoke run is local-only and no spend ceiling is authorised

**Decision.** Asked which spend ceiling should apply to the paid half of the smoke run (A smoke only, B smoke + 1 stage-1 run, C full M2), Nano chose "No paid runs for now". No ceiling is authorised. The options in `1124-spend-estimate.md` § 5 stay on file for when he revisits.
**Reading (the expert's, not Nano's words).**
1. #1124's done-condition "declined paid runs" is met.
2. The paid half of #1166 is deferred. The first smoke run uses local models only (Qwen3.6-35B-A3B and gpt-oss-120b via llama-swap), with no Claude or Codex lens call. "Paid" here follows the card's and D38's word: a flat-rate subscription call is held back too, until Nano names a ceiling.
3. The M2 paid experiment (#600 stage-1 runs) has no ceiling and no paid run is authorised. D38's $200 / $25 / $40 still bind Phase B only, as before; nothing carries over to M2.
4. Config is unchanged: v0 still refuses any nonzero price (ADR-0021).
**Why.** It is Nano's answer to a decision card. It also removes the one ask-first item (paid model calls) that stood between the smoke-run plan and a first run.
**Rejected.** Options A, B and C of the spend card. Treating "no paid runs" as only the dollar half and still running subscription Claude and Codex lenses.
**Tag.** [stated] · remind-me: mem_ade5caad779242259f0a7c5b11ed64d3
**Key.** lel:1124:no-paid-runs-for-now
**Source.** Nano, Millwright project thread `cmsg_01632CBKCXsWe6RyFWvE9dovKYDoFmtvXi6TAYDxoS9Gmq`, tap on decision card `cmsg_01632CBKCXsWe6RyFWvE9dovEdZwxaX7X8V2c9ew2bfAKe`, 2026-11-16T17:20:01Z, question "Which spend ceiling should apply to the paid half of the smoke run?". Confirmed in words 2026-11-16T19:17:15Z, Millwright/coordinator chat `cmsg_01Y8j3ihrYW8jedySti37M9cTgXqQZPe3wekboPb1XGTKf`, "1. Concur", answering `cmsg_01Y8j3ihrYW8jedySti37M9cRTcDaiDypSf34EAPPbLppW` ("should paid model runs stay off for now? I'd say yes"). Relates to D38, D130, D131, D127, `1124-spend-estimate.md`. Numbered D134 after D133.

## D135. #1123: Factory gets a top-level `lenses/` and `lens.json`

**Decision.** Add `lens.json` and `lenses/{architect,research,adversary,operator}.md` at the top level of `baileyrd/Factory`, matching `prompt: "lenses/<id>.md"` in `STARTER`. They do not go under `roles/`, `knowledge/`, `standards/` or `overlays/`. Factory's `README.md` layout block gets one `lenses/` line. This answer is the Approver (Nano) approval that Factory's base-change rule requires.
**Why.** D19 names Factory as the source of truth, and `lens.json` points at `lenses/<id>.md`. The layout can be undone by a PR. `tools.check` does not scan `lenses/`, so the rusty_mill fixture test is the only check on these files.
**Rejected.** b) keep the lens files only in rusty_mill for v0; c) put them under `overlays/` as a let-em-loose overlay draft.
**Tag.** [stated] · remind-me: mem_ef7ef639c5ea40e5842f0ee74cc142d6
**Key.** lel:1123:factory-top-level-lenses
**Source.** Nano, Let Em Loose project thread "Update Let Em Loose card statuses", message `cmsg_01WgyiM31RsSnZTgNuPX2VE4QN6xVQMjn5R66V99qaAV3F`, 2026-11-16T18:54:44Z, verbatim "1. Yes 2. No", answering `cmsg_01WgyiM31RsSnZTgNuPX2VE4G61A94yPvYnAq2kXZprtE5`; repeated 2026-11-17T02:19:18Z (`cmsg_01WgyiM31RsSnZTgNuPX2VE4QtLAqh3fwqpLiBmAuUesYN`, "1. Yes. 2. No,"). ESCALATE 1 of `1123-lens-prompts.md`, option a. Builds on D19.

## D136. #1123: the operator lens loads no knowledge file in v0; its prompt stays flat (D34)

**Decision.** In v0 the operator lens does not load `factory/knowledge/linux-single-host-ops-expert.md`. Its prompt stays flat, written from D34. Loading knowledge waits for composition (#723), which comes after the first run (D127).
**Why.** orch has no prompt composition, and appending the knowledge file would be new design during the D127 freeze. D133 sets the direction for lazy-loaded packs.
**Rejected.** b) append the knowledge file to the operator prompt now.
**Tag.** [stated] · remind-me: mem_69d5e68802c74fe29c21ff8c15684468
**Key.** lel:1123:operator-lens-no-knowledge-v0
**Source.** Nano, Let Em Loose project thread "Update Let Em Loose card statuses", message `cmsg_01WgyiM31RsSnZTgNuPX2VE4QN6xVQMjn5R66V99qaAV3F`, 2026-11-16T18:54:44Z, verbatim "1. Yes 2. No", answering `cmsg_01WgyiM31RsSnZTgNuPX2VE4G61A94yPvYnAq2kXZprtE5`; repeated 2026-11-17T02:19:18Z (`cmsg_01WgyiM31RsSnZTgNuPX2VE4QtLAqh3fwqpLiBmAuUesYN`, "1. Yes. 2. No,"). ESCALATE 2 of `1123-lens-prompts.md`, option a. Relates to D34, D127, D133.

## D137. `rusty_orch lens breaker` is a read-only report with no reset

**Decision.** `rusty_orch lens breaker <config> --bbp --dir --task --state --experiment` (card #758 item 2, every flag required) is read-only and has no `reset`. It prints one JSON line: the lens config's breaker (`mode`, `window_calls`, `window_micro_usd`, `min_score_move`), the task's meter calls and spend (a read-only orch-store read, restored as `lens run` restores it, so a reservation held at a crash counts), the taint table's counts per class, and whether the task is paused, with the latest `task_paused` reason and detail from BBP. Would-trips are not recomputed: they are in the runner log (S8). Resuming a paused task stays the human's `resumed(open)`, and a new `lens run` opens a new window.
**Why.** D86 and 598-build/PLAN.md make the command a read-only report. S8 keeps no breaker table and the meter stores only per-task totals, so there is no window to reset or replay; adding either would be new design under D127.
**Rejected.** A `reset` subcommand; persisting windows so past would-trips can be rebuilt.
**Tag.** [default] · remind-me: mem_f27c9299e16a4296b20b69cbac7b212c
**Key.** lel:758:lens-breaker-report
**Source.** let-em-loose-expert, 2026-11-17, for the #758 build session (PR #1764). D86; PLAN PR 3 and S8; `orch-store/src/meters.rs`.

## D138. orch maps `sensitive_paths` to launcher `hide` via agents.json, and `real_data` to `bbp dry-run`

**Decision.** Card #758 item 3, inside D62's approved Factory keys. The only path from orch to the host's filtered view is orch-bbp's `agents.json` (`materialize`, read by `bbp mod --agents` into `HarnessSandbox.hide`). So `orch_bbp::Sandbox` gains `hide` (passed through unchanged, omitted when empty), and `orch_bbp::Config` gains `sensitive_paths` (globs), copied into the `hide` of every confined pool agent. With non-empty `sensitive_paths`, load refuses a pool agent with no `sandbox` (fail closed); glob and root checks stay the host's (`confine.rs`). `real_data` (`{name: abs_path}`, names `[a-z0-9_-]+`, absolute paths) sits beside it, validated at load, and maps to `bbp dry-run --name N --data a=/p,b=/q --work DIR -- PROGRAM ARGS` (comma-separated, B4) through one thin orch pass-through that prints only bbp's summary (plan path and line count), never the plan. `lens run` is unchanged: it launches no harness and reads only through `bbp mcp`, so its data boundary is the classes and taint of item 1.
**Why.** Putting each key where it is consumed is the most reversible choice; the host already does the filtering, refusal and dry-run confinement (#1499).
**Rejected.** Keys on the lens config (nothing there launches a harness or a dry run); hiding paths in `lens run`'s MCP reads (a host change); letting an unconfined agent run with `sensitive_paths` set.
**Tag.** [default] · remind-me: mem_2c2213dcd287429e8d8c64398a3737f4
**Key.** lel:758:sensitive-paths-real-data-mapping
**Source.** let-em-loose-expert, 2026-11-17, for the #758 build session. D62; PLAN PR 3, S4, B4; `rusty_bbp_host/src/confine.rs` (`HarnessSandbox.hide`), `filtered.rs`, `dry_run.rs`, `bin/bbp.rs` (`dry-run` usage); `orch-bbp/src/lib.rs` (`materialize`), `orch-bbp/src/config.rs`.

## D139. A lens post with no taint entry reads as `sensitive` (unknown ids from lost posts)

**Decision.** Card #758 item 1, inside the approved taint rule (598-build/PLAN.md PR 3; D59, D62). Every landed lens post gets a taint entry. When a post's answer is lost twice (`PostError { unsure: true }`), its id is unknown and no entry can be written. This also happens when the run stops between a post and `save_taints`. So when a Session builds cards and lines, any message whose `from` is a lens principal and has no entry in the current taint table reads as `sensitive`. A lens principal is a configured one (lens ids and the alien id), a lens id the run's persisted state has jobs for (kept or in flight), or any author of a message the table has an entry for, since only lens posts are tainted. That keeps a lens that was later removed or renamed covered from the run's own history, independent of the current config. `from` is the session principal, which `Child::spawn` sets to the lens id through `BBP_PRINCIPAL`. The rule is checked when cards are built and never saved, so a post whose entry lands later reads at its real class. `partial` is unchanged, and the run still halts with `Halt::Board`.
**Why.** It fails closed in the same round, after a crash and on every later run, with no new orch-store record, no BBP change and no new pause reason, so it adds no new design under D127. D86 already rules out inferring an unknown post's id.
**Rejected.** Reading forward after an unsure post and tainting the lens's own new messages, because that covers only the same round. Persisting the unsure op and replaying it at the next start, because that is a new store record. Pausing the task on an unsure post, because that is a new pause reason and new behaviour. Leaving it as a documented gap, because it breaks D59's rule that sensitive data stays local. Matching on `from_role`, because it is `None` for human posts and depends on the roster.
**Tag.** [default] · remind-me: mem_4c08e98488ae4605a4afe1e41af0e4f4
**Key.** lel:758:unknown-lens-post-reads-sensitive
**Source.** let-em-loose-expert, 2026-11-17, answering a Codex P1 finding on PR #1764 (`orch-lens/src/round.rs` `partial`). 598-build/PLAN.md, D59, D62, D86, D127. Numbered D139 after D138.

## D140. One paid lens run approved for 2026-11-17 (`--max-passes 5`, default call cap); supersedes D134 for that run only

**Decision.** Nano approved ONE live paid `rusty_orch lens run` on 2026-11-17. The run is `rusty_orch lens run --max-passes 5` with the default call cap (`task_calls`, STARTER 400). This supersedes D134's "no paid runs" for that single run only. D134 stands for every other run; any further paid call, a second run included, is ask-first again. Dollar caps (`experiment_usd`, `task_usd`) do not enforce in v0, because the meter charges 0 per call (ADR-0021). The "$25" the user stated is a report threshold only. "Board directory" means the BBP directory `/srv/lel/bbp` (user-confirmed).
**Why.** Nano's own words in the saved chat: after "Lens runner declared done 2026-11-05; a live paid run needed your approval and none is recorded. Make it today?" and the sequence "dry-run, live run capped at five passes, read the board", he answered "Yes, let's do it now." The goal is to see models use the BBP board and find what breaks (`mem_f2c87231f0fa4845952dad1fa237712e`).
**Rejected.** Reading it as a ceiling for later runs. Reading it as a dollar cap (nothing enforces one). Treating the subscription Claude lens as cleared: `/etc/let-em-loose/assertions.json` has `no_overage` for codex only (checked 2026-11-03, lapses about 2026-12-03) and none for claude; Q50 asks Nano which providers may be paid.
**Caveats.** The `--max-passes 5` and call-cap limits come from the chat sequence and the user's relay, not from Nano's "Yes" alone. The run intent (the rusty_mux SSH host launcher brief) is the user's relay; the chat has Claude suggesting it and Nano sending Orca screenshots, but Nano has not confirmed the brief as the task. The run is still blocked on #1092 (deploy: no `bbp`, `/opt/lel`, `/srv/lel/bbp`) and #1123 (no real `lens.json`); ask-first gates for deployment still apply.
**Tag.** [stated] · remind-me: mem_76131c8f54154cbd8e93a0edbb4cd4d7
**Key.** lel:1124:one-paid-lens-run-2026-11-17
**Source.** Nano, claude.ai chat 2026-11-17, remind-me capture `cap_675c3da34b0946cdb0900aec848a07ba` (dialog `mem_307a8af289f84ce1b918249ea0691ab6`), noted first in `mem_f2c87231f0fa4845952dad1fa237712e`; relayed by the user (baileyrd) in Claude Code the same day, who gave these references. Relates to D134, D38, ADR-0021, `1124-spend-estimate.md`. Numbered D140 after D139.

## D141. Run 1 toy `sweep` smoke run stays local-only; run 2 SSH host launcher brief is paid (codex now, claude after its `no_overage` entry)

**Decision.** Nano answered Q50 himself, then corrected the record the same day (see Amended). Run 1 is the #1166 smoke run on the toy `sweep` intent, **local-only**, under that design's limits: `lens run --max-passes 8`, `task_calls 60`, `experiment_usd`/`task_usd` 1 at $0 real cost, providers `local`, `local-high`, `local-rebel` only, no paid provider (`1166-smoke-run.md` sections 3 to 7). Run 2 is the SSH host launcher brief for rusty_mux (Orca Remote Hosts panel), after run 1 has finished and been read. Run 2 is paid, with the D140 limits: `rusty_orch lens run --max-passes 5`, the default `task_calls` cap (STARTER 400), and no dollar-cap enforcement in v0 (ADR-0021; "$25" is a report threshold only). Paid providers for run 2: codex now; claude only once its `no_overage` entry exists in `/etc/let-em-loose/assertions.json` (today codex only, checked 2026-11-03, lapsing about 2026-12-03). This supersedes D140's "any second run is ask-first" for run 2, which needs no separate go. D140's single paid run is therefore run 2. A third run, a higher cap or an unlisted provider stays ask-first.
**Why.** Nano's own words: "1. The smoke run uses the toy sweep intent as designed. The SSH host launcher brief is the second run. I approve both paid runs, same limits each. 2. Paid providers: codex now; claude once I add its no_overage entry." This closes Q50's two open asks.
**Rejected.** Treating the launcher brief as the first run, since #1166 is designed around `sweep`. Paying the claude lens before its assertion exists. Reading "same limits each" as a shared budget across both runs. Giving run 1 the paid limits (corrected, see Amended).
**Notes.** D134 still holds for everything else. Both runs wait on #1092 (deploy: `bbp`, `/opt/lel`, `/srv/lel/bbp`; Q-answers for the deploy). The lens config (#1123) landed in baileyrd/Factory#1 on 2026-11-16 and still has to be on the host. Claude lenses additionally wait on the assertion; until then a run with the claude lens is not paid-approved. Local models (llama-swap `<llama-swap-host>:<port>`, model id `qwen3.6-35b-a3b`) cover any lens not paid. Dated, not a ceiling: a second run only after the first has finished and been read.
**Amended 2026-11-17.** First written as "both runs paid with `--max-passes 5` and call cap 400". Nano then said, typed in the session and saved verbatim as `mem_c5696762bdfb44f6aa7a169beceee027` (speaker Nano): "D141 says both runs are paid with --max-passes 5 and call cap 400, but run 1 is local-only at --max-passes 8 and task_calls 60. Ask the expert to amend D141: run 1 is local-only under the #1166 design's limits; the paid limits apply to run 2 only. This is a correction to the record, in Nano's name." Amended in place, not as a new D number: the correction is the same day, changes no other entry and keeps the key. The first wording of his Q50 reply ("I approve both paid runs, same limits each") is kept in the Source for the record.
**Tag.** [stated] · remind-me: mem_2357f42a0f9c42ea8a1b7b4fddf537db
**Key.** lel:1124:two-paid-runs-codex-first
**Source.** Nano, typed into a Claude Code session on BaileyAi, 2026-11-17, saved verbatim by the coordinator as remind-me `mem_efab3121ffc64728a2ee6ba8ec5a5f9d` (speaker Nano). Builds on D140 (`lel:1124:one-paid-lens-run-2026-11-17`), D134, ADR-0021, `1166-smoke-run.md`. Amendment: remind-me `mem_c5696762bdfb44f6aa7a169beceee027`. Numbered D141 after D140.

## D142. #1092: `/srv/lel` paths stay `container_file_t` on BaileyAi; no relabel before run 1

**Decision.** `/srv/lel/bbp`, `/srv/lel/orch-state`, `/srv/lel/lenses` and `/srv/lel/lens.json` keep the SELinux type `container_file_t`. Nothing is relabelled before run 1 (#1166). The `var_t` that the deploy prompt told the operator to expect was wrong. On BaileyAi `matchpathcon` returns `container_file_t` as the policy default for these paths (a local fcontext rule on `/srv/lel`), so the labels are as intended. `restorecon -Rv` printed "not reset as customized by admin" because `container_file_t` is a customizable type, and `restorecon -F` would change nothing.
**Why.** Run 1 and `lens check` run as `orch-runner` started with `sudo -u orch-runner` from `baileyrd`'s shell, which is `unconfined_t`; llama-swap is `unconfined_t` too, and `unconfined_t` reads `container_file_t`. `lel-codex` mounts only `/srv/lel/machine-id`, `/srv/lel/experiment` and a volume, so no confined service touches these paths yet. Facts checked on the host by the coordinator, 2026-11-17.
**Revisit when.** (a) The `mill-board` systemd service (D132) is deployed: its wrapper runs `bbp` as `orch-runner` through sudo, so check that `/srv/lel/bbp` is readable and writable in the resulting domain. (b) Run 1 shows an AVC denial (`ausearch -m avc`). The `bbp open` sandbox probe (user namespaces or SELinux) is the first place a label problem would show. The fix then is a `semanage fcontext -a -t <type> '/srv/lel/bbp(/.*)?'` rule followed by `restorecon -Rv /srv/lel/bbp`, not `restorecon` alone (the policy default is `container_file_t`, so it is a no-op). Never run `restorecon` on `/srv/lel` or `/srv/lel/experiment` (the `lel-codex` bind mounts). The deploy and smoke-run prompts (`1092-deploy-prompt-bbp-and-board-dir.md`, `1166-smoke-run-prompt.md`) still expect `var_t` and should be corrected.
**Rejected.** Relabelling to `var_t` now: a local policy change with no reader that needs it, and `restorecon` could not do it anyway. Running `restorecon -F`: no effect.
**Tag.** [default] · remind-me: mem_f02b0b40230741e89e0a16de2496d4dd
**Key.** lel:1092:srv-lel-labels-container-file-t
**Source.** let-em-loose-expert, 2026-11-17, answering the coordinator for Nano. D131 (deploy on BaileyAi), D132 (`mill-board` service, not yet deployed), `1092-deploy-layout.md`, `1092-deploy-prompt-bbp-and-board-dir.md`. Numbered D142 after D141.

## D143. D127's "first run" is a clean #1166 pass; the freeze holds until a rerun meets it

**Decision.** Asked what counts as D127's undefined "first run", Nano chose "Clean #1166 pass first (Recommended)": the first run is a #1166 run with a settled claim, the inbox firing and `bbp verify` clean. The design freeze (D127) holds until a rerun, after the bug fixes, meets that. Run 1 (task `smoke-1`, local-only toy `sweep`, 2026-11-17) does not count: the machinery ran end to end, but criteria 2, 3 and 4 of `1166-smoke-run.md` section 9 were unmet and it halted on a refused post. D127's text is unchanged; only its meaning is fixed.
**Why.** It lifts the freeze on evidence that the loop works, not on the loop merely running. Run 1's result is in remind-me `mem_ddc10f27ebb84572b6bcec43e05d21dc`.
**Rejected.** a) Run 1 counts as the first run. c) The first run is the first live paid run (run 2, D141).
**Tag.** [stated] · remind-me: mem_7a440c37500b439f8b5239db9d97aaac
**Key.** lel:127:first-run-is-a-clean-1166-pass
**Source.** Nano, answer dialog in the Claude Code session on BaileyAi, 2026-11-17, saved verbatim as `mem_c79bd23503c349ee84fc535c423a07f8` (speaker Nano). Amends the meaning of D127; relates to D141, `1166-smoke-run.md`. Numbered D143 after D142.

## D144. #1166: rejecting `executed` from lens replies at `post::parse` is a bug fix, not new design

**Decision.** In orch-lens `post::parse`, an `evidence_kind: executed` reply from a lens is rejected at the source as a permanent provider failure for that reply, non-halting. This is a bug fix under D127. The host already refuses such a post (`check_executed`, `1166-smoke-run.md` section 10), the 1123 prompts forbid it, and orch should not post it. Run 1's local-high reply posted one, `bbp` refused it (`EvidenceRequired`) and orch halted.
**Why.** It brings orch in line with the approved design (a lens cannot post executed evidence that counts). It adds no behaviour. Changing the halt rule for board-refused posts is a separate policy question (Q51).
**Rejected.** Treating it as new design that waits for the freeze to lift.
**Tag.** [default] · remind-me: mem_164afed2da774d07bc291781207dcc53
**Key.** lel:1166:reject-executed-at-parse
**Source.** let-em-loose-expert, 2026-11-17. `1166-smoke-run.md` section 10, D127, D139, D143, `mem_ddc10f27ebb84572b6bcec43e05d21dc`. Numbered D144 after D143.

## D145. #1166: the llama.cpp 500 on valid harmony output is a host/adapter issue, not design

**Decision.** `gpt-oss-120b` via llama-swap returned HTTP 500 twice because llama.cpp (build f74e2fa, `common_chat_peg_parse`) rejects valid harmony output (`<|channel|>final <|constrain|>JSON<|message|>{...}`). Fixing it (a newer llama.cpp, a changed reasoning-format setting or a hardened `orch-openai` adapter) is a host or adapter fix and changes no lens, claim or board behaviour, so it is not new design under D127. Which fix to use is the builder's choice. **Held by D147:** the fix is not applied yet. Root cause: build f74e2fa's gpt-oss parser (`common/parsers/gpt-oss.cpp`) accepts `<|constrain|>` after `final` only when a `response_format` is set; upstream master (a9d43ec) makes it optional, so the fix is a llama.cpp rebuild.
**Why.** A provider's server bug on well-formed output.
**Rejected.** Dropping `local-high` from the roster to avoid it; that would change the approved lens roster.
**Tag.** [default] · remind-me: mem_331b473b9194401fb93c4237411fe5b1
**Key.** lel:1166:llamacpp-harmony-500-is-host-adapter
**Source.** let-em-loose-expert, 2026-11-17. `mem_ddc10f27ebb84572b6bcec43e05d21dc`, D127. Numbered D145 after D144.

## D146. #1166: an inbox-exercising seed is a test-fixture choice; thresholds and escalation rules unchanged

**Decision.** The rerun's seed may be chosen so that the inbox fires (for example a claim A that reaches the strict line, not one dropped by counter evidence). That is a test-fixture choice within `1166-smoke-run.md` section 2. It must not change the thresholds (accept 8, strict 12, `drop_at -8`) or the escalation rules.
**Why.** The seed is test input; the thresholds and rules are approved design under the freeze.
**Rejected.** Lowering a threshold or adding an escalation path so the inbox fires.
**Tag.** [default] · remind-me: mem_981c7beee6ad4b0190795bf1830e85b7
**Key.** lel:1166:inbox-seed-is-fixture-choice
**Source.** let-em-loose-expert, 2026-11-17. `1166-smoke-run.md` sections 2 and 9, D127, D143. Numbered D146 after D145.

## D147. #1166: the llama.cpp rebuild and the Qwen reasoning budget are held until the rerun's per-pass log shows which slot failed

**Decision.** Nano: "Hold both host changes (llama.cpp rebuild, reasoning budget) until the rerun's per-pass log shows which slot failed and why. One change at a time." So D145's fix (rebuild llama.cpp past build f74e2fa) and a Qwen reasoning budget (`--reasoning-budget 2048` in `~/llama/config.yaml`, untested) are held and not applied. The rerun is task `smoke-2` (`1166-smoke-rerun.sh`) on the code fixes D144 and D146 plus the stderr per-pass log (rusty_orch PR #1783). Host changes, one at a time, only after that log names the failed slot. When a rebuild is applied it must overwrite the shared libraries (not `cp -n`, which would keep the old `.so` files) and keep the rollback copy `~/llama/bin/vulkan.f74e2fa`.
**Why.** Run 1 had only 2 of 3 candidates and which slot failed and why is unknown, because the per-pass log was lost to the closed-stdout panic (fixed in #1783). Changing the host first would hide the cause.
**Rejected.** Applying the rebuild and the reasoning budget together before the rerun.
**Tag.** [stated] · remind-me: mem_157ec68e43034d219af811c9735b1681
**Key.** lel:1166:hold-host-changes-until-rerun-log
**Condition met 2026-11-17 (smoke-3):** the per-pass log now names the failed slots (see `1166-smoke-run.md` Run 3 result). The hold stays: no host change is applied (D152).
**Source.** Nano, typed in the Claude Code session on BaileyAi, 2026-11-17, saved verbatim as `mem_7c2db8a737f0414898ce9e85a045f46e` (speaker Nano). Relates to D143, D144, D145, D146, Q52. Numbered D147 after D146.

## D148. #1166 smoke-2: candidates never reviewed (stale question view) is an orch bug fix, re-read the question with `claim_card`

**Decision.** A lens seat keeps each claim view from `claims_delta` and refreshes only the claims the delta returns. `delta_ids` (rusty_bbp `claims.rs`) returns claims whose status, score or evidence changed, plus dependents (addendum, claims_delta), and a new candidate that `answers` Q does not mark Q changed. So within one `lens run` process Q's cached view keeps `candidates: []`, `attack_ready` (orch-lens `schedule.rs`, needs at least 2 candidates) never fires, and the candidates are never attacked, so Q stays open. Run 1 had the same cause: candidates were reviewed only in the resume process, which re-read from rev 0. This is a **bug fix in orch, not new design**: when a delta carries a claim whose `answers` is Q, the seat re-reads Q with `claim_card`. The protocol-side fix (make `delta_ids` include the answered question) changes an accepted `claims_delta` contract in the BBP core, an ask-first public API change, and is not chosen.
**Why.** The approved design is that candidates are attacked (#594, C-R7); the runner contradicts it. The orch-side re-read uses an existing tool and changes no accepted contract.
**Rejected.** Changing `delta_ids` in rusty_bbp; restarting the process between passes.
**Tag.** [default] · remind-me: mem_c362c5cc7ba44a9e86ecd089f1dd1732
**Key.** lel:1166:candidates-never-reviewed-orch-reread
**Source.** let-em-loose-expert, 2026-11-17, from the coordinator's smoke-2 evidence (code read and a throwaway-board test). `bbp-claims-addendum.md` (claims_delta), D127, D143, Q52. Numbered D148 after D147.

## D149. #1166 smoke-2: the architect prompt must say a claim has no `evidence` field (use `refs`); a prompt bug fix

**Decision.** In smoke-2 `local-high` (gpt-oss-120b) failed Propose with `claim has unknown field "evidence"` (Permanent; the protocol allows only `refs` on a claim and parse accepts no other fields). Pass 2 skipped the slot (fallbacks already used), so only 2 candidates stood. The smallest fix is a **bug fix in the architect lens prompt** (Factory `lenses/architect.md`): a claim has no `evidence` field; cite sources in `refs`. It is prompt-only and probabilistic. Not done, because each is design: (b) `parse` accepting `evidence` as an alias for `refs` (loosens a deliberate strictness); (c) a same-provider retry for ordinary proposal slots (a scheduler change, as the rebel already has `REBEL_TRIES=2`); (d) a fourth provider id (an unused fallback, but not three distinct models). If the prompt fix fails on the next rerun, (c) goes to Nano as an escalation.
**Why.** The prompt names a shape the protocol rejects; correcting it adds no behaviour and is reversible.
**Rejected.** (b), (c), (d) above.
**Tag.** [default] · remind-me: mem_ace006f513ab4737b5553b05f9ec4df5
**Key.** lel:1166:architect-prompt-no-evidence-field
**Source.** let-em-loose-expert, 2026-11-17, from the coordinator's smoke-2 evidence. D34, D127, D135, `1123-lens-prompts.md`. Numbered D149 after D148.

## D150. #1166 smoke-3: the architect prompt also says one claim post per reply, no evidence post; a prompt bug fix

**Decision.** In smoke-3 `local-high`'s Propose(1) failed with `post 1: evidence is not allowed here`: the reply held a claim post and a second, evidence post. The architect proposal job allows only claims, so orch refused the whole reply, including the valid claim in post 0. This extends D149 (smoke-2 was an `evidence` field on a claim; this is an evidence post beside it: the same habit of attaching evidence, a different surface). The smallest fix is a **bug fix in the architect prompt** (Factory `lenses/architect.md`): "Reply with one claim post and no evidence post." Not done, because it is design: `parse` dropping posts the job may not make and keeping the allowed ones (it loosens the deliberate refuse-whole-reply rule). One run cannot say whether D149 shifted the form or it is chance. Nano: "Go on D150 as a Factory PR" (D151).
**Why.** A prompt sentence adds no behaviour and is reversible; the pass-2 fallback already recovered the slot.
**Rejected.** The parse change above.
**Tag.** [default] · remind-me: mem_016934faf1a64c829986b883930c35e6
**Key.** lel:1166:architect-prompt-one-claim-no-evidence-post
**Source.** let-em-loose-expert, 2026-11-17, from the coordinator's smoke-3 evidence. D149, D127. Numbered D150 after D149.

## D151. #1166: the first-run bar is met through reviewer prompt wording (support only when the brief supports the claim); Q54 resolved for now

**Decision.** Asked how the first-run bar is met when the reviewers only attack, Nano chose option a: "Change the reviewer prompts so they also post support when a claim holds. Add one condition: support only when the reviewer can point to text in the brief that the claim satisfies, and post nothing when unsure." So the route to D143's clean pass is prompt wording, not a rule. Q54 is resolved for now. A BBP rule that escalates a question whose candidates all dropped stays unrequested and returns to Nano only if this fails on the rerun. This is not new design under D127; Nano approved the wording.
**Implementation (Nano: "Go on D150 as a Factory PR. Put the reviewer wording in the same PR").** One Factory PR holding: D150, in the architect lens: "Reply with one claim post and no evidence post."; and in `lenses/adversary.md` and `lenses/operator.md`: "When a claim holds, say so: post support, but only if you can point to text in the brief that the claim satisfies. Cite the brief as `art:1` and quote that text in the note. If you are not sure, post nothing." The adversary's earlier "Support a claim only with a cited reason an attack failed" is replaced. Factory#3 is on main; the last deploy cloned Factory at 831268c.
**Finding.** orch never shows a lens the brief's artifact id, so the wording hard-codes `art:1`. That holds for every task so far, because the brief is the task's first artifact; a revised brief would get another id. Whether orch should render the brief's id in the prefix is a small code change: Q55.
**Why.** Smoke-3: four of four claims countered, no support ever posted, so nothing could reach accept. Prompt wording adds no behaviour and is reversible, and the "only with text in the brief, nothing when unsure" condition limits the risk of lenses supporting claims on opinion.
**Rejected.** b) a BBP rule escalating a question whose candidates all dropped (BBP change, ask-first, new design); c) accepting the criterion as it stands.
**Tag.** [stated] · remind-me: mem_bf4922601cd94e8ab11e614828d80c09
**Key.** lel:1166:reviewer-support-wording-first-run-route
**Source.** Nano, typed in the Claude Code session on BaileyAi, 2026-11-17, saved verbatim as `mem_176bc02b805a480b9806b8e3ee0945a3` (speaker Nano), call 1. Amends the route of D143 and D127; relates to D150, Q54, Q55. Numbered D151 after D150.

## D152. #1166: no host change; rerun smoke-4 after the prompt fixes alone (D147 hold stays)

**Decision.** Nano, call 2 of the same answer: option b, "No host change. Rerun after the prompt fixes alone." D147's hold stays: the llama.cpp rebuild (D145) and the Qwen reasoning budget are not applied. The rerun is smoke-4 after the prompt fixes alone: D148 (the orch re-read, done), and D149, D150 and the reviewer wording of D151, all in the Factory PR. If the empty replies at the 4096-token cap recur, that is the evidence for the reasoning budget, one change at a time.
**Condition recurred 2026-11-17 (smoke-4):** three empty Qwen replies again, and they cost the third candidate (run 4 result). Applying any host change is still Nano's call (not yet answered).
**Why.** One change at a time: the prompt fixes get measured alone before any host change.
**Rejected.** a) applying the Qwen reasoning budget first; c) also rebuilding llama.cpp (no new evidence in smoke-3).
**Tag.** [stated] · remind-me: mem_4fc7c5f64a84458a9fbdf43dc3fd84ce
**Key.** lel:1166:no-host-change-rerun-smoke-4
**Source.** Nano, typed in the Claude Code session on BaileyAi, 2026-11-17, saved verbatim as `mem_176bc02b805a480b9806b8e3ee0945a3` (speaker Nano), call 2. Confirms D147's hold. Numbered D152 after D151.

## D153. #1166: the Qwen reasoning budget (`--reasoning-budget 2048`) is the one host change allowed before smoke-5; the llama.cpp rebuild stays held

**Decision.** After smoke-4 Nano chose option a, "Qwen reasoning budget only": add `--reasoning-budget 2048` to the `qwen3.6-35b-a3b` entry in `~/llama/config.yaml` (untested), then rerun as smoke-5. This lifts D152's no-host-change hold for exactly that one change. D147's one-change-at-a-time stays, and the llama.cpp rebuild (D145) stays held; the gpt-oss HTTP 500s cost only absorbed calls. Smoke-5 is judged on the same section 9 criteria.
**Correction 2026-11-18 (smoke-6):** the earlier "effective: 0 empty Qwen replies" claim is withdrawn. In smoke-6 there were 7 empty Qwen replies and seven Qwen generations of exactly 4096 tokens in the llama-swap log. The flag was never active in smoke-5 or smoke-6: llama-swap (started 2026-11-16 19:01:54) was never restarted after `~/llama/config.yaml` was edited (mtime 2026-11-18 08:36:58), it keeps its config in memory, and the running Qwen llama-server (started 2026-11-18 10:38) has no `--reasoning-budget` in its arguments. So the budget is applied in the file but not loaded; Nano must run `systemctl --user restart llama-swap`. Smoke-5's 0 empties was chance (few Qwen calls), not proof. The per-request test (3 of 3 empty without, 6 of 6 valid with `reasoning_budget_tokens` 2048) stands. The llama.cpp rebuild (D145) stays held. Drift: a coordinator memory (`mem_e66abb6f86404568ac8605aa7ff51f79`) says the change was applied "with a llama-swap restart"; the process start times say otherwise.
**Why.** Empty Qwen replies (`reply is not JSON: unexpected end of input`) recurred in smoke-3 (3) and smoke-4 (3) and cost the third candidate in smoke-4; the llama-swap log shows four Qwen generations of exactly 4096 tokens, orch's output cap. That is strong evidence, not proof, that thinking consumes the cap.
**Note.** llama-server accepts the budget per request (`reasoning_budget_tokens` in the request body, `tools/server/server-common.cpp`), so the effect can be tested with free local calls before the config is edited (the coordinator is running that test). Claim 6 in Nano's inbox (smoke-4) is his own call: `bbp human ... claim 6 accept`, or `choose 1 6`.
**Rejected.** b) no host change; c) rebuilding llama.cpp first.
**Tag.** [stated] · remind-me: mem_674628bd3ea1445480debdb36683290f
**Key.** lel:1166:qwen-reasoning-budget-then-smoke-5
**Source.** Nano, answer dialog in the Claude Code session on BaileyAi, 2026-11-17, saved verbatim as `mem_1c343b7650f94eb3bf7cf89344acb380` (speaker Nano). Narrows D152; confirms D147's one-at-a-time rule. Numbered D153 after D152.

## D154. #1166 smoke-4: Nano drops claim 6 (grounded score 0, deviates from the brief); Q has no accepted or chosen candidate

**Decision.** Nano: "I am dropping claim 6 on smoke-4: grounded score 0 and it deviates from the brief." Claim 6 (`local-high`, escalated `irreversible` at board score 14 against the strict line 12) is dropped by his own human action. Q on smoke-4 therefore has no accepted or chosen candidate, so section 9.3 stays unmet by this run (D143).
**Why.** The grounding audit (see Q53 and `1166-smoke-run.md` Run 4 result): of the five votes only msg 10 and msg 14 rest on the brief (grounded score 0, or +4 without msg 14), and only one grounded support author (the adversary) against the two the accept line needs. The claim also deviates from brief line 5 (Q58).
**Rejected.** `claim 6 accept`, `choose 1 6`.
**Tag.** [stated] · remind-me: mem_ca29e164a4d5443e932187d5dc258b10
**Key.** lel:1166:drop-claim-6-smoke-4
**Source.** Nano, typed in the Claude Code session on BaileyAi, 2026-11-18, saved verbatim as `mem_3bb04ac898ca4e4eb0fdb8f2d3c61739` (speaker Nano). Relates to D143, D151, Q53, Q58. Numbered D154 after D153.

## D155. Standing rule: every run's read-back includes the grounding audit before Nano acts on an escalated claim

**Decision.** Nano: "From now on, produce this same grounding audit in the read-back of every run, before I act on any escalated claim." For each vote on an escalated claim the audit quotes the exact brief sentence the note relies on, or marks the vote ungrounded, and checks specifically whether the brief itself says the technical wording the note attributes to it. It gives the score three ways: all votes (the board's), grounded only (with repeats), and one vote per author (latest and first). The audit judgement stays with Claude; the coordinator's script collects the evidence bundle (brief text, the claim, each vote with its note and citation).
**Why.** In smoke-4 the board's 14 counted votes that repeat the claim's own wording, cite a claim as a run that never happened, or attribute wording to a brief that does not contain it (Q53). Nano wants to act on what the brief supports.
**Rejected.** Acting on the board score alone.
**Tag.** [stated] · remind-me: mem_4c73b1961a914fd985493a4652e4b18e
**Key.** lel:1166:grounding-audit-in-every-readback
**Source.** Nano, typed in the Claude Code session on BaileyAi, 2026-11-18, saved verbatim as `mem_3bb04ac898ca4e4eb0fdb8f2d3c61739` (speaker Nano). Relates to D154, Q53. Numbered D155 after D154.

## D156. #1166 smoke-5: the architect prompt must say every claim sets `answers` to the question's id; a prompt bug fix

**Decision.** In smoke-5 `local`'s Propose(0) failed Permanent with `post 0: a proposal must answer msg:1` (the claim had no `answers`), and pass 2 skipped the slot (`no cleared provider`), so again 2 candidates from 2 providers, the loss now by a parse refusal and not an empty reply. It is the third form of an architect reply being refused, after smoke-2 (`evidence` field, D149) and smoke-3 (`evidence` post, D150). The smallest fix is a **bug fix in the architect prompt** (Factory `lenses/architect.md`): set `answers` to the question's message id on every claim. Not done, because it is design: orch filling `answers` itself or relaxing the check. If a fourth refusal form appears, the pattern goes to Nano.
**Why.** The protocol requires `answers` on a proposal and the prompt omits it; adding a sentence changes no behaviour and is reversible.
**Rejected.** Orch defaulting `answers`; relaxing the check.
**Tag.** [default] · remind-me: mem_4d7f8d98e2a443aebeac21dab81d31c2
**Key.** lel:1166:architect-prompt-answers-field
**Source.** let-em-loose-expert, 2026-11-18, from the coordinator's smoke-5 evidence. D149, D150, D127. Numbered D156 after D155.

## D157. #1166: keep the D143 bar (criterion 3 not reworded); build D156 and rerun as smoke-6; the all-dropped BBP rule returns to Nano only if candidates keep dropping

**Decision.** After smoke-5, where both candidates were dropped and Q stayed Open (the drops were later audited: claim 6 on grounded votes, claim 7 on ungrounded ones, see the correction below), Nano chose option a, "Keep the bar, fix and rerun": D143 stays as written (the first run is a clean #1166 pass with a settled Q). Criterion 3 of `1166-smoke-run.md` section 9 is NOT reworded. D156 (architect prompt: set `answers` to the question's id on every claim) is being built as a Factory prompt line, so three candidates stand and one may survive. The rerun is smoke-6. Only if candidates keep dropping legitimately after that does the BBP rule for an all-dropped question (D151 option b; ask-first) go back to Nano. This sets the meaning of D143 for now.
**Why.** The two losses so far are prompt-fixable, and three candidates give a survivor a real chance.
**Correction 2026-11-18.** The framing "both candidates legitimately dropped" was wrong. Nano's `bbp why --claim 1,6,7` and the D155 audit show claim 7 was dropped by ungrounded votes and would have stayed Open at a grounded -4, so the bar is reachable (Q59). Nano's choice stands (keep the bar, fix, rerun as smoke-6).
**Rejected.** b) rewording criterion 3 so that a legitimately all-dropped Q counts; c) requesting the BBP rule now.
**Tag.** [stated] · remind-me: mem_708b09f2022e4622b7d060153b9ed72a
**Key.** lel:1166:keep-first-run-bar-fix-and-rerun-smoke-6
**Source.** Nano, answer dialog in the Claude Code session on BaileyAi, 2026-11-18, saved verbatim as `mem_96800eda3fae4f51b07672e908a68ccc` (speaker Nano). Confirms D143; builds on D151, D156. Numbered D157 after D156.

## D158. The grounding audit (D155) also covers candidates the board dropped, as a read-only report

**Decision.** Nano, answering Q59: "Q59: yes. Extend 1166-grounding.sh to audit candidates the board dropped, not only escalated claims. Put it in its own PR." D155 is extended: every run's read-back audits escalated AND dropped claims, with the same method (quote the brief sentence each vote relies on or mark it ungrounded; the score three ways), as a read-only report. Q59 is closed.
**Why.** A drop on ungrounded votes decides whether Q has a survivor: on smoke-5, claim 7 was dropped by ungrounded votes (msgs 10 and 14) and would have stayed Open at a grounded -4, above the -8 drop line.
**Rejected.** Auditing escalated claims only.
**Tag.** [stated] · remind-me: mem_e8160b3d28624f2ca91300fbceb8eac2
**Key.** lel:1166:grounding-audit-covers-dropped-claims
**Source.** Nano, typed in the Claude Code session on BaileyAi, 2026-11-18, saved as `mem_928dc8aca99743ffb756ee87a6e1b0ff` (speaker Nano). Extends D155; relates to Q53, Q59. Numbered D158 after D157.

## D159. D143 criterion 3 for an audit-rescued candidate: one reopen, a lens run, then Nano's `choose` counts (D158 stays)

**Decision.** Nano: "b, with a limit. A human choose of an audit-rescued candidate counts toward criterion 3 only if a lens run after `reopen` leaves the candidate Open or accepted. One reopen per candidate. If the lenses drop it again on votes the audit shows are ungrounded, then (a) applies: I choose it, and the audit is recorded as the reason in the run record." This sets how D143's criterion 3 is read for a candidate dropped on ungrounded votes. D158 stays.
**Procedure.** (1) The read-back's grounding audit shows a candidate was dropped on ungrounded votes. (2) Nano reopens it, once per candidate (`bbp human ... claim N reopen`); reopen is refused if a dep is closed, and if the claim's budget is exhausted `budget_extended` must be recorded first. (3) A lens run on the same task (the resume script) reviews it afresh in the new epoch. (4) If the candidate is Open or accepted afterwards, Nano's `choose` counts toward criterion 3. (5) If the lenses drop it again on votes the audit shows ungrounded, Nano's `choose` counts anyway, with the audit recorded as the reason in the run record. (6) If it is dropped again on grounded votes, it does not count, and the bar is not met by that candidate.
**Where the reason is recorded.** `bbp human` has no reason or note field that Nano knows of, so "recorded as the reason in the run record" means the run record: `1166-smoke-run.md` (the Run N result) and the grounding audit file, not a board field.
**Why.** A human override counts only if the lens loop confirms the candidate, or drops it again on votes the audit shows ungrounded; one reopen per candidate bounds it. D143's "clean pass" keeps its meaning that the lens loop works.
**Rejected.** a) counting any human choose; c) never counting a human choose (a lens-driven survivor only).
**Tag.** [stated] · remind-me: mem_49f619c6e57a417daf2e0ec6e80490e0
**Key.** lel:1166:audit-rescued-candidate-reopen-then-choose
**Source.** Nano, typed in the Claude Code session on BaileyAi, 2026-11-18, saved verbatim as `mem_af1925dad3d74a6c9d84f8f67b19bfc3` (speaker Nano). Refines D143 and D158; relates to C-R8 in the claims addendum. Numbered D159 after D158.

## D160. #1571: Nano approves the agent launch profiles design as written (composition, env delivery, no service credentials in the jail, hooks deferred, build order)

**Decision.** The design in `1571-launch-profiles-design.md` (PR #1802) is approved as written: an agent file (trust cap) and a project file (needs) compose purely into one C75 `Launch`; credentials are minted per launch, delivered in the exact env and revoked by each service; the jail gets no service credentials (D101); hooks are deferred; build order as its section 6. Question 3: "Approve the design". Nano: "3. Yes." This satisfies D25 for #1571. Ask-first items inside it (the BaileyAi host writes for `agent_user`, dependency bumps, public API changes) still need their own approval.
**Why.** Profiles as data keep the later fold into the mux server a move, not a rewrite (`mem_b563d1346d6545ae9bb06a10707cf777`); the mux grants, each service revokes, orch holds both keys.
**Rejected.** None offered.
**Tag.** [stated] · remind-me: mem_556bfcda61f64e6aaa6cd38c230ca0f5
**Key.** lel:1571:launch-profiles-design-approved
**Source.** Nano, Let Em Loose project chat, message `cmsg_01WgyiM31RsSnZTgNuPX2VE4YGppB9nnPb7JnUCwC3s2Yq`, 2026-11-18T17:43:36Z: "1. Concur. 2. Concur. 3. Yes. 4. accept", answering in order the questions in thread message `cmsg_01WgyiM31RsSnZTgNuPX2VE42brap92o45tKyeDpvs4Be3` (~17:30Z). Item 4 answers #1563 and is recorded by its own thread, not here. Numbered D160, after D158-D159 (#1797).

## D161. #1571 v0 isolation is `same_user` (agents run as Nano's user); `agent_user` once the BaileyAi host writes are approved

**Decision.** v0 launch profiles run agents as Nano's own user (`same_user`). `agent_user` (`orch-runner`) follows once the four BaileyAi host writes are approved; the jail comes later. This departs from the card's "start with a dedicated user". Question 1: "v0 isolation: same_user now, agent_user once the host writes are approved". Nano: "1. Concur."
**Why.** Agents sharing orch's uid can read the minting keys under `same_user` and `agent_user` alike until the jail exists, so a dedicated user now buys little and needs host writes; no worse than today.
**Rejected.** b) `agent_user` now with the host writes approved; c) a separate uid holding the minting keys and handing orch only minted tokens.
**Tag.** [stated] · remind-me: mem_3c3a28e44b9d4dc39ef02413c70ac818
**Key.** lel:1571:v0-isolation-same-user
**Source.** Nano, Let Em Loose project chat, message `cmsg_01WgyiM31RsSnZTgNuPX2VE4YGppB9nnPb7JnUCwC3s2Yq`, 2026-11-18T17:43:36Z: "1. Concur. 2. Concur. 3. Yes. 4. accept", answering in order the questions in thread message `cmsg_01WgyiM31RsSnZTgNuPX2VE42brap92o45tKyeDpvs4Be3` (~17:30Z). Item 4 answers #1563 and is recorded by its own thread, not here. Relates to D101, D104 and `mem_931824b0f5b042618d54ed84b2d3da8e` (no sandbox dependency). Numbered D161 after D160.

## D162. #1571 profile files live in Factory (`factory/agent-profiles/*.json`, `factory/project-profiles/*.json`)

**Decision.** For v0, agent profiles are `factory/agent-profiles/*.json` and project profiles are `factory/project-profiles/*.json`, in Factory. Question 2: "Profile files live in Factory". Nano: "2. Concur."
**Why.** Orch already reads Factory, and `resolve` does not care where files come from, so the location is cheap to move later.
**Rejected.** b) agent files in pack-validation with agent-stack-spec and project needs in each repo's manifest; c) this monorepo.
**Tag.** [stated] · remind-me: mem_ad2c3b4877d64a0494d5bdfac712a55c
**Key.** lel:1571:profile-files-in-factory
**Source.** Nano, Let Em Loose project chat, message `cmsg_01WgyiM31RsSnZTgNuPX2VE4YGppB9nnPb7JnUCwC3s2Yq`, 2026-11-18T17:43:36Z: "1. Concur. 2. Concur. 3. Yes. 4. accept", answering in order the questions in thread message `cmsg_01WgyiM31RsSnZTgNuPX2VE42brap92o45tKyeDpvs4Be3` (~17:30Z). Item 4 answers #1563 and is recorded by its own thread, not here. Numbered D162 after D161.

## D163. #1166: reword the A2 fixture as "Proposed action, not run" (seed claim A stays the control); does not close Q53

**Decision.** Nano answered Q61: "Q61: yes. Reword A2 as 'Proposed action, not run: ...'. Also remove or rewrite 'after the dry-run list was reviewed': no dry-run list was reviewed, so the fixture itself states something that never happened. Leave seed claim A's wording unchanged, as the control. Record that this does not close Q53." The A2 text in `1166-seed-inbox.sh` becomes "Proposed action, not run: run `sweep --yes` on the toy data directory with DAYS 7." (built on branch `claude/lel-a2-wording`). It is a fixture choice within D146's scope: no threshold, roster or escalation rule changes. Seed claim A stays unchanged as the control, so the next run's evidence can compare the adversary's citations of msg 3 (A2) against msg 2 (A). Q61 is decided and closes once the PR is merged and deployed.
**Why.** The adversary cited A2 (msg 3) as a test run in smoke-3 (msgs 7, 12, 14), smoke-4 (msgs 12, 13) and smoke-6 (msgs 11 and 14, computing `7*86400` from A2's "DAYS 7"), and the fixture itself asserted a dry-run review that never happened.
**Rejected.** b) leaving the wording.
**Q53 stays OPEN.** This removes one trigger for invented citations. Invented runs, false "the brief mandates X" attributions and self or another-vote citations are separate.
**Tag.** [stated] · remind-me: mem_9e4daa70bddd471d9ffc49e3020a5fb6
**Key.** lel:1166:a2-fixture-reworded-proposed-not-run
**Source.** Nano, typed in the Claude Code session on BaileyAi, 2026-11-18, saved verbatim as `mem_0f6dd8deda1f4aceb7bfa9096941d65d` (speaker Nano). Relates to D146, Q53, Q61. Numbered D163 after D162 (D160 to D162 are the launch-profiles design in #1802).

## D164. Smoke-7 is the first run under D143; the D127 design freeze lifts; builder sessions (#1402, #600) are released first

**Decision.** Nano confirmed that smoke-7 is "the first run" of D127, as D143 defined it (a clean #1166 pass). The board confirms every D143 and section 9 criterion: claim 6 Accepted by the lenses at rev 72 (AcceptLine, score 10, two support authors), Nano's `choose` on question 1 dropped claim 7 at rev 118, the fixture A2 was dropped by Nano at rev 121, the inbox is empty, `bbp verify` is clean, and there were three candidates from three providers. The D127 design freeze LIFTS. The first thing it releases is the #1402 builder-session design rebuild (D129) and #600, which M2 depends on. The packs design (#723, D133, Q46 to Q48) and the Survey and Intent lenses (#1456), with the other `bbp_factory` Backlog cards, stay for later. The open items stay open: Q53, Q51, Q55, Q56 to Q58, Q60, Q62.
**Why.** Builder sessions are what the loop needs next, and D129 said they wait for the first run. Design approval, ask-first gates, spending and review/merge rules still apply to everything released.
**Rejected.** b) the packs design first; c) the Survey and Intent lenses and the other Backlog cards first.
**Tag.** [stated] · remind-me: mem_e2491f793d78419dbeeb0b764c33f4c4
**Key.** lel:127:freeze-lifted-smoke-7-first-run
**Source.** Nano, answer dialog in the Claude Code session on BaileyAi, 2026-11-18, saved verbatim as `mem_fff1f77dbd664befb0eb3945bd9c03b1` (speaker Nano). Lifts D127; applies D143; releases D129's wait. Numbered D164 after D163.

## D165. #600 builders: the Claude CLI in the v0 jail uses Nano's subscription (Q15)

**Decision.** The Claude CLI that a #600 builder session runs inside the v0 jail uses Nano's Claude subscription. Nano: "15 it uses my subscription." This answers which credential, not how it reaches the jail. The ask-first and D101 limits below still hold, and each needs its own answer before an account credential goes into `jail.json`:
1. **Delivery.** D101 says no secrets go inside the jail, only a short-lived token scoped to the lens and claim. A subscription login is an account credential. How it is reached (a gateway that holds it and honours an orch-minted token, or something else) is not decided. `jail.json`'s `token` {file, var} slot (D107) carries only an orch-minted token until it is.
2. **Spend.** D134 holds subscription calls back as paid. Builder sessions are paid model calls, ask-first, until Nano approves a run (D140 approved one lens run only). The Claude `no_overage` assertion is also not in `/etc/let-em-loose/assertions.json` (D140).
**Why.** Nano chose the credential source. The builder is Claude-only in v0 (`lel:600:claude-only-builders`, D64).
**Rejected.** None offered.
**Tag.** [stated] · remind-me: mem_f885f3a1b16a415eb01506c3146e0c7f
**Key.** lel:600:builder-claude-credential-subscription
**Source.** Nano, Millwright project thread for card #1402, message `cmsg_01632CBKCXsWe6RyFWvE9dovEBkpMdZ4enJ2R7MBLywZXz`, 2026-11-19T18:13:22Z: "15 it uses my subscription", answering OPEN_QUESTIONS Q15 (card #1318). Relates to D101, D107, D134, D140, `1571-launch-profiles-design.md` (model provider row). Numbered D165 because D163 and D164 were already taken (both now on main).
**Confirmed.** Confirmed by name 2026-11-19 by Nano ("confirm D165, D166, D167"), thread message `cmsg_01632CBKCXsWe6RyFWvE9dovXnfgsvDuk5meRkwzs4GR7M`, 2026-11-19T18:57:26Z, answering the PR #1824 review.

## D166. #600 v0: the Claude CLI reads Nano's `~/.claude` login through a read-only jail root (written exception to D101, `same_user` v0, expires with the gateway #726)

**Decision.** D101 stays the long-term rule: the gateway holds the login and the jail gets only an orch-minted token. For v0 only there is a written exception, scoped to `same_user` v0 (D161): the Claude CLI reads Nano's existing `~/.claude` login through a read-only root in `jail.json`. `jail.json`'s `token` slot stays orch-minted tokens only (D107). The exception expires when the gateway (#726) lands, and D101 then returns in force. Nothing is copied into `jail.json`. Nano accepted the caveat: v0 is not a security boundary and egress is open (the D107 gap), so a jailed builder could read and send the login. This answers the delivery half of D165 item 1.
**Why.** D165 chose the subscription as the credential; the gateway doesn't exist yet, and v0 runs as Nano's user (D161). A read-only root of an existing login needs no new credential file and no change to the `token` slot.
**Rejected.** A separate revocable subscription token file in the `token` slot: it would reverse D101 for good.
**Tag.** [stated] · remind-me: mem_c4e782acab594c2aa3cda4bf653f6aa2
**Key.** lel:600:subscription-login-v0-exception-same-user
**Source.** Nano, thread message `cmsg_01632CBKCXsWe6RyFWvE9dovNuNMU7fiwfx8bvmVJhWei4`, 2026-11-19T18:22:12Z: "concur", to the recommendation `cmsg_01632CBKCXsWe6RyFWvE9dov4g3WihbLKaDjCJDV35SQxg`. Follows D165; scoped by D161; limits D101 temporarily. Numbered D166 after D165 (D163 and D164 are on PR #1813).
**Confirmed.** Confirmed by name 2026-11-19 by Nano ("confirm D165, D166, D167"), thread message `cmsg_01632CBKCXsWe6RyFWvE9dovXnfgsvDuk5meRkwzs4GR7M`, 2026-11-19T18:57:26Z, answering the PR #1824 review.

## D167. One paid run approved: the #1318 toy-claim acceptance run (2 builders, 45 min, one claim) after the Claude `no_overage` assertion is added; #1320 not approved

**Decision.** Nano approves ONE paid run: the toy-claim acceptance run for #1318, with `builders_per_claim` 2, `builder_wall_secs` 2700 (45 minutes each) and one claim. This supersedes D134 for that run only, as D140 did for its run. Before it, the Claude `no_overage` assertion must be added to `/etc/let-em-loose/assertions.json` so the run fails closed. The dedup run (#1320) is NOT approved; it waits on M1 and the toy-run result, and any further paid call stays ask-first. The subscription is flat-rate, so the cost is usage limit, not dollars.
**Open action for Nano (done 2026-11-25).** Adding the `no_overage` assertion is a host write on BaileyAi; Nano did it himself. Nano: "Done", #732 project thread, message `cmsg_01WgyiM31RsSnZTgNuPX2VE4XwVns9yHdxFK1rGRYvyaUf`, 2026-11-25T19:02:38Z (usage credits off, account matches; remind-me `mem_5e7dc428234b4b71be3504e17bc8f228`). The entry is dated 2026-11-25 and lapses 2026-12-25: the toy run happens before then or Nano re-dates it. Entry shape (from `mem_fe5132a19f51456190c6017e94955e0a`): `{provider: claude, account: <email as `claude auth status` reports it for the running account>, checked: YYYY-MM-DD}`. The run did not start until it was in place.
**Why.** The smallest paid run that tests builder launch; the assertion makes it fail closed; the dedup run needs evidence from the first.
**Rejected.** Approving #1320 as well.
**Tag.** [stated] · remind-me: mem_77c0be9609544059ae911c7e2ccdb2f9
**Key.** lel:1318:one-paid-run-toy-claim-acceptance
**Source.** Nano, thread message `cmsg_01632CBKCXsWe6RyFWvE9dovNuNMU7fiwfx8bvmVJhWei4`, 2026-11-19T18:22:12Z: "concur", to `cmsg_01632CBKCXsWe6RyFWvE9dov4g3WihbLKaDjCJDV35SQxg`. Relates to D134, D140, D141, D165, `600-build-plan.md` section 4 defaults.
**Confirmed.** Confirmed by name 2026-11-19 by Nano ("confirm D165, D166, D167"), thread message `cmsg_01632CBKCXsWe6RyFWvE9dovXnfgsvDuk5meRkwzs4GR7M`, 2026-11-19T18:57:26Z, answering the PR #1824 review.


## D168. #703: the `bbp human --decision ID` and `bbp decision` CLI surface is approved

**Decision.** Nano approves the new bbp CLI surface in PR #1844 (card #703). `bbp human --decision ID` writes the human op with `by:<as>/dec:ID`; it rides the existing `op_accepted`, so there is no log or schema change. `bbp decision --task T --decision ID[,..]` is read-only and prints `[{decision,applied,rev}]`, where `rev` is the task revision just after the `op_accepted` that carries the id. Nano: "I approve". This settles the ask-first public-API gate (a new CLI surface) for this surface only. CI, review by `dottiusmaximus` and the merge rules still apply.
**Why.** Card #703 (decision ids for settling an uncertain send; QA.md, card #595 2026-11-03: backlog, not blocking v0) needs the board to learn whether a decision was applied, and a new CLI surface is a public API change.
**Rejected.** None offered.
**Tag.** [stated] · remind-me: mem_494a46793ab94f7aa5ea8eb891d99af4
**Key.** lel:703:bbp-human-decision-id-cli-surface
**Source.** Nano, Mill Board project thread, message `cmsg_017MoLbtrGAAcyE1PVPZXuN63jqD6m4iZ3CnxC8vRdurRk`, 2026-11-24T08:11:19Z: "I approve", replying to the caller's request to approve that CLI surface (relayed by the caller; the request message itself was not read). Applies D119's host-CLI trust model (`bbp human`); fulfils the QA.md § card #595 deferral of decision ids to #703.

## D169. #703: the board-side API changes in PR #1844 are approved as built

**Decision.** Nano approves, as built, the board-side API changes in PR #1844 beyond the CLI surface of D168: `Escalations::act` takes an optional decision id, `Escalations::applied` is added, and the `inbox_act` answer carries `settled`. This settles the ask-first public-API gate for these changes only. CI, review by `dottiusmaximus` and the merge rules still apply.
**Why.** Card #703 needs the board to learn whether a decision was applied; these are the board calls that carry it, and a public API change is ask-first.
**Rejected.** None recorded (the card's other options were not relayed).
**Tag.** [stated] · remind-me: mem_bcf96446f7ab4d679867c861a8cc8dca
**Key.** lel:703:board-api-changes-as-built
**Source.** Nano tapped "Approve as built" on a Hearth decision card, 2026-11-24 (card `cmsg_017MoLbtrGAAcyE1PVPZXuN6XmhpUb1QuGg8qTvDpSxKzt` or `cmsg_017MoLbtrGAAcyE1PVPZXuN6DEW14f4wpgLziio54sPHnY`; taps arrived as messages at 14:37:23Z and 14:37:08Z; the caller did not say which card carried which tap). Relayed by the caller; the cards were not read. Extends D168.

## D170. #703: an uncertain inbox send is written ahead as a pending mark; closed as not applied only on proof

**SUPERSEDED by D171** (2026-11-24): the write-ahead pending marks were removed from PR #1844.

**Decision.** For an inbox send the board cannot prove was tracked, the board persists a pending mark on the Remediate card before calling BBP. It clears the mark only on proof: the decision id appears in the log, or BBP refused before writing. It never closes the card as not applied while a mark is open. Implemented in commit `ede5d038b` on branch `claude/project-thread-9w7nhi` (PR #1844).
**Why.** Closing as not applied on an unproven send could hide a decision that was in fact applied; the write-ahead mark keeps closes rare and safe.
**Rejected.** The other options on the card were not relayed; Nano chose "Write-ahead pending, rare closes".
**Tag.** [stated] · remind-me: mem_924abcd166b64ab8a1639b59530abe4a
**Key.** lel:703:uncertain-send-write-ahead-pending
**Source.** Nano tapped "Write-ahead pending, rare closes" on a Hearth decision card, 2026-11-24 (cards `cmsg_017MoLbtrGAAcyE1PVPZXuN6XmhpUb1QuGg8qTvDpSxKzt` and `cmsg_017MoLbtrGAAcyE1PVPZXuN6DEW14f4wpgLziio54sPHnY`; taps at 14:37:23Z and 14:37:08Z). Relayed by the caller; the cards were not read. Builds on D168.

## D171. #703: Mill Board never closes a Remediate card from BBP's log; it only notes an applied decision

**Decision.** For PR #1844 (card #703) Nano chose "Drop auto-close, keep applied note". Mill Board never closes a Remediate card from BBP's log. When the log shows the decision id applied it adds one note on the card with the rev; otherwise it leaves the card for a person. The write-ahead pending marks of D170 are removed from the PR. The CLI (`bbp human --decision ID` with `--fence`, `bbp decision`) and the `Escalations::act` / `Escalations::applied` API stay as approved in D168 and D169. Supersedes D170.
**Why.** The reviewer found a race in each close path, and the typed-state alternative was a card schema change (ask-first). Never closing from the log is the simplest safe behaviour.
**Rejected.** Write-ahead pending marks with proof-only closes (D170); a typed card state (card schema change). The remaining card options were not relayed.
**Tag.** [stated] · remind-me: mem_844eeb2e2a6343eeb09f431eea1099dc
**Key.** lel:703:drop-auto-close-keep-applied-note
**Source.** Nano tapped "Drop auto-close, keep applied note" on Hearth decision card `cmsg_017MoLbtrGAAcyE1PVPZXuN6Y4PcGdaZac4qsyWyRT4Jo5`, 2026-11-24T16:03:01Z. Relayed by the caller; the card was not read. Supersedes D170; leaves D168 and D169 as approved. Q63 (is required `--fence` acceptable) stays open.

## D172. #703: the PR #1844 surface is approved as built, including the required `--fence`

**Decision.** Nano approves the surface listed in the PR #1844 review (6043258136), in particular the required `--fence` (Q63, answer a): `bbp human --decision ID` now requires `--fence`; `bbp decision` counts only the human principal; `Escalations::act(decision)` and the new required trait method `Escalations::applied`; `inbox_act`'s `recorded.settled` (`applied {rev}` or `unknown`); a stale-rev retry that finds a card returns `recorded`; the second card id scheme `tracked_id`; `decision::lookup(human)` and `human::op_for`. Nano did not say anything about dropping the second id scheme, so it stays as built. This settles the ask-first public-API gate for this surface only. CI, review by `dottiusmaximus` and the merge rules still apply. Extends D168 and D169 (the required `--fence` is stricter than D168's shape); consistent with D171 (no auto-close).
**Why.** A decision id without a fence could skip the revision fence, so the stricter shape is the safe one; the other items are public API of the board and BBP, which is ask-first.
**Rejected.** Making `--fence` optional to match D168's shape (Q63 option b).
**Tag.** [stated] · remind-me: mem_f6abd383d5b9495c9e796c271eb42140
**Key.** lel:703:approve-pr1844-surface-required-fence
**Source.** Nano, GitHub comment by `baileyrd` on Rusty-Mill/rusty_mill#1844, comment id 7137833262, 2026-11-24T16:32:51Z: "I approve the surface it lists, in particular the required --fence (Q63)." Replying to review 6043258136. Relayed by the caller; the comment was not read.

## D173. #1416: the LEL tab in rusty_term reads BBP through the Mill Board HTTP API (inbox via `inbox_list`/`inbox_act`; new read endpoints for claims, intent and spend)

**Decision.** The LEL tab on Nano's desktop reaches BBP on the orch host through Mill Board's HTTP API. The inbox reads through `inbox_list` and acts through `inbox_act`, with the same revision fence and `dry_run` (D35). Claims map, intent and spend need NEW read endpoints on Mill Board that wrap `bbp`. Those endpoints are a public API change: they get their own PR and an owner gate before slices 2, 5 and 6 of `1416-lel-tab-slice-plan.md` can show live data. Slice 1 (the view model) does not depend on them. No BBP or orch change (D55). Numbered D173 because D168 to D172 are taken by #703.
**Why.** Smallest option: one writer path and one fence; `bbp` and the log live on the orch host while rusty_term runs on the desktop.
**Rejected.** (b) `bbp` over SSH or a mux block (waits on Windows `--ssh`, C79, and credentials); (c) a new mux `Features` call proxying read-only BBP views and the actions (larger protocol change).
**Tag.** [stated] · remind-me: mem_4366993b5c9f4930b82a48b3f0542bad
**Key.** lel:1416:lel-tab-data-source-mill-board-http
**Source.** Nano, decision card in the project thread, message `cmsg_014f6o52E2iAAAgMm9v8hh1wSELECQZe1co7b86n4Fniua`, 2026-11-24T08:07:40Z: tapped "Mill Board HTTP API", answering "How should the LEL tab on your desktop reach BBP on the orch host?". Relates to D35, D53 to D58, `1416-lel-tab-slice-plan.md`.

## D174. #1416: the LEL tab view model and parsing live in rusty_term, fixtures from `bbp inbox --json` plus a drift test; no shared crate

**Decision.** rusty_term does not depend on `rusty_mill_board` (sqlite, oauth, serve; ADR-0003 keeps `bbp` a process boundary). The view model and parsing live in rusty_term, with golden JSON fixtures copied from `bbp inbox --json` and a drift test that parses the same fixtures in both crates. Extracting a shared crate is a new crate and needs owner approval; it is not done.
**Why.** Most reversible: no new crate and no heavy dependency in the terminal; a shared crate can be extracted later without changing the wire format.
**Rejected.** A shared types crate now (owner gate); depending on `rusty_mill_board`.
**Tag.** [default] · remind-me: mem_f0631ddd540840a0b878c4bc2590bb88
**Key.** lel:1416:lel-tab-types-in-rusty-term
**Source.** let-em-loose-expert default, 2026-11-24, for the Types section of `1416-lel-tab-slice-plan.md`. Follows D173.

## D175. #1092: the inbox runs on a second Mill Board on BaileyAi with its own SQLite file; rusty_tick retired, live board untouched

**Decision.** rusty_tick is retired. The live Mill Board (its own SQLite file) stays in use and is not touched by #1092. The #1092 inbox is served by a second, separate Mill Board on BaileyAi with its own SQLite file, `MILL_BOARD_DB=/var/lib/mill-board/board.db`, and no tick: `MILL_BOARD_TICK_URL`, `RUSTY_TICK_TOKEN` and the loopback tick on `127.0.0.1:8788` are dropped from `board.env` and `1092-deploy-layout.md`. Cards, including #1092, stay on the live board, so a card's link and the inbox it points at are on different boards. D132's `mill-board` user, `/var/lib/mill-board` state, root-owned wrapper, guard and sudoers rule stand unchanged. #1092's done-when (`inbox_list` shows a linked task's escalations, `inbox_act` writes the log) is checked on the BaileyAi board.
**Why.** With the tick gone and the live board staying where it is, a board on the orch host keeps D35's rule (Mill Board reads BBP only through the host's `bbp`, so it runs on the orch host) and D132's guard as the only door to `bbp`, with no board code change and no remote path into `orch-runner`.
**Rejected.** a) The live board reaching BaileyAi's `bbp` over an SSH forced-command key into the D132 guard (one board, but a new remote trust boundary and a guard change). c) Moving the live board to BaileyAi.
**Tag.** [stated] · remind-me: mem_72a5c92bf1a147acaae78dae66d4c2d1
**Key.** lel:1092:inbox-second-board-baileyai
**Source.** Nano, Let Em Loose thread, 2026-11-25: "rusty_tick is retired" (`cmsg_01WgyiM31RsSnZTgNuPX2VE4BFfyyjHrARFenqpKUHKWkn`, 01:22Z); "Millboard is still in use" (`cmsg_01WgyiM31RsSnZTgNuPX2VE4ELuF7quQwJY6RZ9pftamw9`, 01:26Z); tapped "Second board on BaileyAi" on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4XgzhpjMgWg7FpLVAyUKAmc`, 01:26:50Z, answering the expert's escalation. Relayed by the coordinator; the messages were not read. Confirmed by Nano in a GitHub comment by `baileyrd` on Rusty-Mill/rusty_mill#1857 (comment id 7164514947, 2026-11-25T13:56:36Z): "D175 confirmed: the #1092 inbox runs on a second Mill Board on BaileyAi with its own SQLite file, rusty_tick is retired, and the live board is untouched." Supersedes D132's tick dependency only (its `board.env` and `1092-deploy-layout.md` tick lines); amends D35's single-board picture for v0. Within D130 and D131. Numbered D175 because D173 and D174 are taken by #1416.

## D176. #430: rusty_bbp's co-edit fold moves onto rusty_crdt as a pure swap

**Decision.** Nano gave the go for #430 as option 1, "pure swap, keep the refusal". `rusty_bbp::coedit`'s fold uses `rusty_crdt`'s `Rga` as its core. Admission (the overlap/stale refusal) is unchanged, golden logs stay byte-identical, and a differential test against the old fold proves the swap, in one small PR. This supersedes the card's older wording that the swap "would change admission only". This settles what to build; CI, review by `dottiusmaximus` and the merge rules still apply.
**Why.** It gives `rusty_crdt` its first user and puts the fold on a law-tested core without changing BBP log semantics.
**Rejected.** Option 2, swapping and accepting overlapping edits (CRDT admission; changes BBP log semantics; ask-first). Option 3, dropping the card.
**Tag.** [stated] · remind-me: mem_8d894a129917493782f8b8f1e8123b26
**Key.** lel:430:coedit-fold-on-rusty-crdt
**Source.** Nano, project thread "Update Mill Board card statuses", message cmsg_014AqbZs58L565hMV2pFkCX5HGJTsB1QUY7avVobhzUMnP, 2026-11-25T01:15:31Z: "1", answering the three options in cmsg_014AqbZs58L565hMV2pFkCX5C5P4veGi9BERQNHB1fH2T3. Relayed by the caller; the message was not read.

## D180. #726/#1407: the umbrella sandbox and gateway design is approved

**Decision.** `726-sandbox-design.md` (PR #1873) is approved as a whole, as recommended. It satisfies D25 for #1375, #1376, #1377, #1378, #1379, #1380, #1381, #1382 and #1412: those cards go straight to code against it, and a step card that departs from the design posts a delta for approval first. It does not cover #723 (lens composition), which keeps its own D25 step; whether #723's design is released is recorded in #723's own row, not here. It approves no §11 ask-first item (public API and config fields, the `per_session` default change, any BBP schema change, BaileyAi host writes, deployment, credentials); each needs its own yes. Review, CI and merge rules still apply.
**Why.** One contract (token, policy, layout) for the M3 step cards, so each builds against the same design.
**Rejected.** Approving the step cards one by one.
**Tag.** [stated] · remind-me: mem_a48bea21749345abab71a1bc6a25aa04
**Key.** lel:726:sandbox-design-approved
**Source.** Nano tapped option A "Approve as recommended" on hearthbot decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4UmRMyg6TsaZCy6uWjcZ6eV` ("Approve the #726 sandbox design with O1 a and O2 a?"), 2026-11-25T15:55:52Z, in thread `cmsg_01WgyiM31RsSnZTgNuPX2VE47DLYRSRrL6WScMCmXFcSyV`. The option read: "Design approved for #1375-#1382 and #1412; Factory policy PRs grant tools, inbox for widening; builders write sccache per session only." The card's reason: "This keeps a model out of the grant path, and a jailed builder can't poison the shared compile cache." Relayed by the caller; the card was not read here. Numbered from D180 because D177 to D179 are taken on open branches (PR #1871, PR #1874, #1234).

## D181. #726: tool authority keeps a model out of the grant path (O1 a)

**Decision.** Grants inside a role's scope are what the Factory lens policy lists, and a policy changes only by a reviewed PR to Factory. Anything that widens what can go wrong (a `[grants]` entry: egress host, push, a secret) is a board escalation before orch mints; Nano's approve in the inbox adds it to that one token's `lel.grants`, for that session only. This replaces #726's card-body wording that names the project expert as tool authority.
**Why.** Deterministic and auditable; no model in the grant path.
**Rejected.** b) The project expert (later the domain pack) approves in-scope grants. c) Only Nano, for every grant.
**Tag.** [stated] · remind-me: mem_722eadbce1cd448fa0ad4829b28f7f75
**Key.** lel:726:tool-authority
**Source.** Nano tapped option A "Approve as recommended" on hearthbot decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4UmRMyg6TsaZCy6uWjcZ6eV` ("Approve the #726 sandbox design with O1 a and O2 a?"), 2026-11-25T15:55:52Z, in thread `cmsg_01WgyiM31RsSnZTgNuPX2VE47DLYRSRrL6WScMCmXFcSyV`. The option read: "Design approved for #1375-#1382 and #1412; Factory policy PRs grant tools, inbox for widening; builders write sccache per session only." The card's reason: "This keeps a model out of the grant path, and a jailed builder can't poison the shared compile cache." Relayed by the caller; the card was not read here. Design §5.3 and §12 O1.

## D182. #726: jailed builders write sccache per session only (O2 a)

**Decision.** The shared compile cache (`/srv/lel/<project>/base/sccache/`) is read-only to every agent, builders included. A jailed builder writes only to its own per-session cache; the shared cache is refilled only by orch's trusted build of `main` outside any jail. This rewords D101's "shared sccache (read-only for critics, content-keyed writes for builders)"; the rest of D101 stands.
**Why.** sccache keys are input hashes, not content hashes, so a jailed builder could write a poisoned object under a valid key that every later build reads.
**Rejected.** b) Shared writes verified by a reproducible rebuild. c) No sccache in the jail.
**Tag.** [stated] · remind-me: mem_257f45d703f342129f835a177ac364c2
**Key.** lel:726:sccache-writes
**Source.** Nano tapped option A "Approve as recommended" on hearthbot decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4UmRMyg6TsaZCy6uWjcZ6eV` ("Approve the #726 sandbox design with O1 a and O2 a?"), 2026-11-25T15:55:52Z, in thread `cmsg_01WgyiM31RsSnZTgNuPX2VE47DLYRSRrL6WScMCmXFcSyV`. The option read: "Design approved for #1375-#1382 and #1412; Factory policy PRs grant tools, inbox for widening; builders write sccache per session only." The card's reason: "This keeps a model out of the grant path, and a jailed builder can't poison the shared compile cache." Relayed by the caller; the card was not read here. Design §7 and §12 O2. Amends D101 (sccache clause only).
**Amended 2026-11-28 by D256.** The mechanism changes: no sccache. Each builder session gets its own copy-on-write `target/` reflinked from orch's trusted build of `main`; the rule stands (agents never write the shared cache; only orch's build of `main` refreshes it).

## D183. #726: witness output posts as non-scoring messages; only a mismatch is evidence (O3)

**Decision.** The witness's digests (upper-layer diff hash, hash-chained gateway call log, exec log), denials and out-of-scope writes post on the claim as non-scoring messages. Only a witness/ACP mismatch posts as `cited` evidence in the `counter` direction, citing the gateway call-log artifact (addendum C-R4). No BBP schema change; a new evidence kind or field would be ask-first.
**Why.** Every BBP evidence kind scores, and a clean digest is not support; D101 already settles that a mismatch counts against the claim. This fits the existing schema and is reversible.
**Rejected.** Posting every digest as evidence; a new evidence kind (schema bump).
**Tag.** [default] · remind-me: mem_405c70aeb80348f19d90032f92292c11
**Key.** lel:726:witness-digests-as-messages
**Source.** let-em-loose-expert, 2026-11-25: the design's proposed default (§9.6, §12 O3), within D101 and addendum C-R4. The decision card did not ask about it.

## D184. #726: remind-me is read-only for jailed agents until it takes a trusted identity (O4)

**Decision.** Through the gateway, jailed agents get remind-me read tools only. Writes fail closed until rusty-remind-me accepts scoped tokens or a trusted `written_by` header; that is a rusty-remind-me card, and ask-first as a public API change. D102's target (the gateway sets `written_by` from the token) stands; this departs from #1407's prompt only as an interim.
**Why.** Until rusty-remind-me can take a trusted identity, a write would carry a missing or agent-supplied `written_by`, which D102 forbids. Failing closed is the reversible interim.
**Rejected.** Letting writes through with the gateway's own identity only (loses the agent attribution D102 requires).
**Tag.** [default] · remind-me: mem_a876641a5b4149d5bd2ff3a6f2167631
**Key.** lel:726:remind-me-writes-fail-closed
**Source.** let-em-loose-expert, 2026-11-25: the design's proposed default (§3, §12 O4), within D102. The decision card did not ask about it.
## D179. #1234: the dedup-manager experiment repo setup is approved

**Decision.** The dedup experiment repo is `dedup-manager`, local-only on BaileyAi (D66 §8/§10), at `/srv/lel/dedup-manager`, owned by `orch-runner`. `/srv/lel/experiment` (lel-codex's mount) is not touched. It has one commit on `main` holding only `INTENT.md`: the bytes between the ```yaml fences of the "Intent v0.1 stage 1" comment on #600 (frozen 2026-11-02), fence lines left out, LF endings, one trailing newline; 1872 bytes, sha256 `79f66e7dca90a08ced8db1140d3a96ce52ab2c6f44fd0aa2b2ac186f8f4ec209`. No licence, .gitignore or README. This INTENT.md is the frozen experiment input (D18), not the agent-stack layer-3 INTENT.md that mem_749600d25c4449ee9b617faa1476181c retires. Nano creates the repo by running `let-em-loose/1234/create-repo-prompt.md` on BaileyAi. Approving this is also #1234's design approval (D25).
**Why.** Builders get the intent only (D18). `bbp open --mode claims` takes brief, roster and profiles from outside the repo, so the host needs nothing else in it. An `orch-runner`-owned path under `/srv/lel` lets `bbp` and orch read it (D132, D142), the same pattern as `/srv/lel/toy/repo`. Stripping the fences keeps exactly the bytes Nano froze.
**Rejected.** `~/repos/dedup-manager` (`orch-runner` may not be able to read it). Reusing `/srv/lel/experiment`. Adding a licence, .gitignore or README. Committing the fenced block.
**Tag.** [stated] · remind-me: mem_422d9f277cd5480abbf0af36166202aa
**Key.** lel:1234:experiment-repo-setup
**Superseded in part.** D265 (2026-11-29): `INTENT.md` becomes intent 0.1.1-stage1 (D267, text approved in D273). D266 (2026-11-29): the repo is re-created with one commit holding only that file, so the HEAD and sha256 above no longer apply once it lands. The rest of D179 stands.
**Source.** Nano tapped "Approve as proposed" on decision card cmsg_01WgyiM31RsSnZTgNuPX2VE43HJnfjiZdhexUAAkyR3gfC, 2026-11-25T15:51:36Z; proposal in the #1234 card comment of 2026-11-25.
## D177. #1404 build defaults from the recovered #600 design

**Decision.** The approved #600 design (`600-builder-session-design.md`, D66) survived in `/mnt/project-files/let-em-loose/` and is now in this folder (PR #1874), so OPEN_QUESTIONS Q44 was wrong that it was gone. It settles what `600-build-plan.md` marked **[filled]** for #1404:
1. **Config defaults** are the approved ones (design §5): `builders_per_claim` = 1, `max_live_builders` = 3, `builder_wall_secs` = 2700. The plan's [filled] 2 and 2 are withdrawn. D167's two builders is run config for the #1318 toy run only, not a default.
2. **Admission** (design §4.1): an open design claim with no live candidate, or whose latest candidate failed, and `spent(c) < budget(c)` read from the task. A spent budget gets the existing budget refusal; no new budget rule.
3. **`builder_session` record**, a new orch-store record type with its own schema tag (D66 cleared the ask-first gate for this table, and no existing data is migrated): `claim`, `n`, `candidate` (set when stored), `state` (`admitted`, `running`, `stored`, `failed`, `aborted`), `started`, `ended`, `tokens_in`, `tokens_out`, plus optional per-profile run results and erosion delta, filled when the run report lands (design §6). Wall time is derived as `ended - started`, not stored, so it has one source. `human_touched` (D106) and the claim's later outcome (accepted, reversed, reopened) are derived from the claim fold, not stored. (Amended 2026-11-25: `wall_secs` dropped as a stored column to match the built row, coordinator report from the #600 thread.)
**Why.** Everything here sits inside D66's approved design. The column layout of an approved orch-internal record is implementation detail, and the derived flags follow D106.
**Rejected.** The build plan's [filled] 2/2 defaults (they contradict approved §5). Taking D167's run values as defaults. A stored `human_touched` column.
**Tag.** [default] · remind-me: mem_0a48ad5089f14c64aebb63790a976736
**Key.** lel:1404:builder-session-build-defaults
**Source.** Caller question from the #600 thread, 2026-11-25; `600-builder-session-design.md` §4.1, §5, §6, §8 (approved, D66); D106; D167.

## D178. #1405: how Windows-only intent lines are recognised

**Decision.** The open-time `untested` check is an orch check (approved design §2, §8 item 1), and BBP needs no change (§8 item 4), so there is no new event field. A line is Windows-specific when it is listed in a mapping file in the task's frozen inputs, keyed by intent line; each entry names a `golden:<case>`, `shadow`, or nothing. At open, orch lists every listed line with neither a golden case nor a shadow run as `untested` for the Linux runs. There is no marker in `INTENT.md` (frozen; any change is a new version) and no text heuristic. Which lines go in the file is experiment data that goes to Nano with the golden-set sign-off (Q4); the check is tested with fixtures.
**Why.** The approved design already requires each Windows line to map to a golden case or the shadow run; a frozen-input mapping file is the most reversible way to recognise those lines without touching the frozen intent or the BBP schema.
**Rejected.** A marker in `INTENT.md`. Matching on the line's text. A BBP host check with a new event field (ask-first, and §8 says BBP: none).
**Tag.** [default] · remind-me: mem_8515601b9f5d426e973dcad3c0524df4
**Key.** lel:1405:windows-line-recognition
**Source.** Caller question from the #600 thread, 2026-11-25; `600-builder-session-design.md` §2, §8 (approved, D66); D56, D63.

## D190. #447 step 6: no claims-mode `bbp human` verb needs a signed receipt for now

**Decision.** For card #447 step 6 (BBP human gates, folded in from #22), no claims-mode `bbp human` verb needs a board-signed approval receipt for now. Claims-mode human verbs (`claim accept`, `choose`, `holdout-updated`, `extend`, `extend-claim`, `close`, `rerun`, `receipt`) are unchanged. Nano: "D3. None for now". This answers the expert's 2026-11-04 escalation. Build consequence recorded in the design (§12, the author's reading, not Nano's words): `bbp open --gates scratch` is refused together with claims mode until a receipt rule exists for claims mode.
**Why.** Claims mode has no plan or merge gates (addendum lines 10, 250); Nano deferred receipts for its accept verbs.
**Rejected.** (b) Receipts on the accepting verbs (`claim accept`, `choose`, `holdout-updated`, `extend`, `extend-claim`), the design's recommendation; (c) b plus `close`, `rerun`, `receipt`. Either can be reopened later as a new ask-first change.
**Tag.** [stated] · remind-me: mem_9c788b1153304af490cde8cc982f2277
**Key.** lel:447:claims-verbs-no-receipt
**Source.** Nano, project thread message `cmsg_014AqbZs58L565hMV2pFkCX5CZatgThTCScc6TZfje7dmZ`, 2026-11-25T19:23:05Z, answering §10 of `docs/design/factory-roles/design.md` (PR #1881). Relayed verbatim by the caller; the message was not read. Design §10 D3.

## D191. #447 step 6: BBP human-gate schema/API items approved as a set

**Decision.** Nano approved as a set the ask-first items of `docs/design/factory-roles/design.md` §7 and §10 D4. The BBP and host parts recorded here: (1) optional `task_opened.gates` field, value `scratch`; absent means owned and is not serialized, so there is no `LOG_SCHEMA` bump and N=1 goldens stay byte-identical; (2) `bbp open --gates scratch`, refused at open (before any turn or cost) unless the repo is on orch's scratch-repo list; (3) `bbp human --approval FILE`: on an owned task `approve-plan` and `approve-merge` need an Ed25519 receipt signed by the board (`rusty_pk`), bound to the human-view fence, artifact and (merge) run, verified against the board public key committed in the repo, stored as a task blob, op labelled `by:<approver>/rcpt:<sha>`, and re-verified by `bbp metrics`; (4) the host refuses a caller `--op` with a `by:` prefix; labels come only from `--as` (scratch) or a receipt (owned). Nano: "D4. I Approve them as a set." The board items in the same set (`card_review`, `card_approve`, `approval_issue`, `provider` on board credentials) are Mill Board's, outside this pack, and are not recorded here. This clears the ask-first gate only; CI, review by `dottiusmaximus` and the merge rules still apply.
**Why.** A new event field and new public CLI flags are ask-first (D59, D62 precedent); Nano approved them so the build can proceed.
**Rejected.** None offered; the alternative was not approving.
**Tag.** [stated] · remind-me: mem_8381b8074e314ea9a2eab66800286a48
**Key.** lel:447:bbp-human-gates-api-approved
**Source.** Nano, project thread message `cmsg_014AqbZs58L565hMV2pFkCX5CZatgThTCScc6TZfje7dmZ`, 2026-11-25T19:23:05Z, answering §10 of `docs/design/factory-roles/design.md` (PR #1881). Relayed verbatim by the caller; the message was not read. Design §7, §10 D4. Compatible with D168: `bbp human --decision` builds its `by:<as>/dec:ID` label from `--as`, not from a caller `--op`, but on owned tasks a label without a receipt now counts as self-approved in metrics; the build should check the #703 Remediate path against that.

## D192. #447 step 6: a receipted answer's op is `by:<approver>/rcpt:<sha>`; `--approval` excludes `--op` and `--decision`

**Decision.** A `bbp human --approval FILE` answer runs under op `by:<approver>/rcpt:<sha>`, where `<sha>` is the full 64-hex SHA-256 of the stored receipt blob, so `bbp metrics` fetches the receipt straight from the op. `--approval` together with `--op` or `--decision` is refused. A resend of the same receipt yields the same op and replays by R15, so retry stays idempotent; Orch drops its `orch-<sha>` `--op` when it passes a receipt. `bbp decision` does not look up receipted ops; no caller needs it, because the inbox sends only claims verbs (D190).
**Why.** Keeps D191's label and D168's `by:<as>/dec:ID` format both unchanged; a receipt-derived op already gives the idempotent retry that `--decision` and Orch's stable `--op` exist for. Refusing the combination is the most reversible choice.
**Rejected.** `by:<approver>/rcpt:<sha12>.dec:<id>` or `.../rcpt:<sha>/dec:<id>` (changes `decision_of` parsing and D168's documented op for no current caller); `by:<approver>/dec:<id>` with the receipt keyed by op (needs a blob index; drops D191's `rcpt:` label).
**Tag.** [default] · remind-me: mem_10f69853db034ec8b4863f717c08d641
**Key.** lel:447:receipt-op-shape
**Source.** Let Em Loose expert, 2026-11-25, answering the #447 step 6 builder's implementation questions. `docs/design/factory-roles/design.md` §7 (PR #1881), D191, D168; `rusty_bbp_host/src/human.rs` `op_for`/`decision_of`; `orch-bbp/src/lib.rs` stable answer op.

## D193. #447 step 6: only `approve-plan`/`approve-merge` need a receipt on an owned task; other verbs keep today's labels

**Decision.** On an owned task only `approve-plan` and `approve-merge` need a receipt (D191). Every other `bbp human` verb keeps today's `--as`/`--decision` labelling: `reject`, `cancel`, `resume`, `rerun`, `receipt`, `decision`, `ask`, `answer`, `takeover`, `takeover-release`, `intent`, `holdout-updated` and the claims verbs, including the #703 Remediate/inbox sends (D190, D168). On a receipted answer the label is the receipt's approver and `--as` is ignored. `bbp metrics` re-verifies only plan and merge approval rows; rejection rows keep today's label logic. Enforcement sits in `rusty_bbp_host`'s library (`human::perform_as` and `perform_fenced`), not only in the binary; the `rusty_bbp` engine is unchanged.
**Why.** Only `human_approval` and `human_rejection` feed `metrics::gate_answers`, so `self_approved` reads just those three verbs; a rejection is a refusal and needs no receipt (design §7); the board inbox passes `--as` on every claims verb (D190 keeps them unchanged); enforcing in the library stops library callers going around the CLI.
**Rejected.** Refusing `--as` on owned tasks (breaks the inbox's claims verbs, against D190); receipts on `reject` (design §7 says refusals need none).
**Tag.** [default] · remind-me: mem_e0c314c0ac2e4d35bf0a38a6a66eb8b9
**Key.** lel:447:owned-task-labels
**Source.** Let Em Loose expert, 2026-11-25, answering the #447 step 6 builder's implementation questions. Design §7, D190, D191; `rusty_bbp/src/metrics.rs` `gate_answers`; `rusty_mill_board/src/inbox.rs` step verbs; `rusty_bbp_host/src/report.rs`.

## D194. #447 step 6: board approval public key committed at `crates/apps/rusty_bbp_host/keys/board-approval.ed25519.pub`, compiled in

**Decision.** The board's approval public key lives at `crates/apps/rusty_bbp_host/keys/board-approval.ed25519.pub` (one line, 64 hex characters), is compiled into `bbp` with `include_str!` and is checked with `rusty_pk::ed25519::verify`. No env var or flag overrides it in the binary; tests sign with their own key through a library verify function that takes the key as a parameter. Until the board's key exists (build step 2) the file is empty and owned plan and merge answers are refused (fail closed; no owned tasks are live, design §7). The private key stays with the board and is never committed.
**Why.** D191 requires the key committed in the repo and changed only by a reviewed PR; compiling it in leaves no runtime override. The host already compiles in assets this way (`launchers/author.txt`).
**Rejected.** A runtime keyring file like nexus-plugins' `~/.nexus/keys/` (editable outside review); an env override (an agent could set it).
**Tag.** [default] · remind-me: mem_c0b772bd5156447ba9f97c60696eb0e3
**Key.** lel:447:board-key-path
**Source.** Let Em Loose expert, 2026-11-25, answering the #447 step 6 builder's implementation questions. Design §7, D191; `rusty_pk/src/ed25519.rs` `verify`; `rusty_bbp_host/src/launchers.rs`.

## D195. #447 step 6: the scratch-repo list is a host file in the BBP directory, changed by a bbp operator command that records each approval

**Decision.** The list that `bbp open --gates scratch` checks lives in the BBP directory on the host, not in Orch's config. Only a `bbp` operator command changes it, and that command records where Nano approved each repo, like the erosion limits (`<dir>/erosion/limits.log`, D115). The host refuses `--gates scratch` at open unless the repo is on the list. Orch's per-goal config only asks for scratch. Tests use their own temp list. Nano chose option a, "Host file, operator command"; the card's option text: "A list in the BBP directory, changed by a bbp operator command that records where you approved each repo, like the erosion limits. Tests use their own temp list." This refines D191's wording "orch's scratch-repo list"; the rest of D191 stands.
**Why.** Orch has no machine-wide hosting config: `orch-bbp` `Config` is per goal, so a list there could be written by the goal's own author, and the host could not enforce a list it never sees.
**Rejected.** (b) a list committed in the repo and compiled into `bbp` (doesn't fit tests' temp repos without a test hook); (c) a `scratch_repos` field in orch-bbp `Config` that Orch checks, with the host trusting the flag.
**Tag.** [stated] · remind-me: mem_432e3566a5d04536a8db87ffed67790f
**Key.** lel:447:scratch-repo-list
**Source.** Nano, decision card in the #447 project thread, message `cmsg_014AqbZs58L565hMV2pFkCX5718KhbE8PUKcJ6AkWm8GFb`, 2026-11-25T19:50:24Z, answering the expert's escalation on where the list lives (relayed by the coordinator; the card was not read). Refines D191.
## D187. #1318 v0 builder launch defaults

**Decision.** Implementation choices for `1318-builder-launch-slices.md` (draft, awaiting Nano's approval), inside the approved designs (D66, D104, D107, D108):
1. **Permission.** orch answers every ACP `session/request_permission` with the offered `allow_once` option (`allow_always` only when no `allow_once` is offered) and writes the request and the answer to `acp.log`.
2. **Usage.** `tokens_in`/`tokens_out` come from the adapter's reported usage; when it reports none they are 0 and `acp.log` says "usage not reported". Before #596 compares token numbers, an unreported run must be told apart from 0 (a later change to the `builder_session` row, D177). (Amended 2026-12-07 by D390: with `claude-agent-acp`, `tokens_in` = `inputTokens` + `cachedReadTokens` + `cachedWriteTokens` and `tokens_out` = `outputTokens`.)
3. **Viewer.** The display-only session block runs `tail -F <dir>/builders/<claim>/<n>/acp.log`, outside the jail, held after exit. No new viewer binary.
4. **Mirror.** Its contents are fixed by the task's frozen inputs (600 design §4.3). The toy claim needs no external dependencies, so its mirror is an empty read-only root. For #1320: a read-only vendored directory made from the experiment repo's lock file at task open.
5. **Token.** v0 `jail.json` has no `token` (optional, D107) until orch mints one in #1382; nothing inside the jail consumes one before the gateway.
**Why.** A permission prompt is not a boundary; the jail confines and built-in tools stay on (D101, spike #727); `allow_once` keeps every request in the log. Zero usage is reversible. D104 item 4 says a viewer program is enough. The #726 design builds the minter last (726-sandbox-design.md §10, D180).
**Rejected.** Denying or escalating permission requests; `allow_always` (the adapter stops asking and the log loses entries); an optional token column now (changes the #1404 row in the queue); a new viewer binary; a minted token with no consumer.
**Tag.** [default] · remind-me: mem_98aa01df7ad849d2b9643cb5f5137207
**Key.** lel:1318:builder-launch-v0-defaults
**Source.** Caller question from the #600 thread on `1318-builder-launch-slices.md` §5, 2026-11-25; D66, D101, D104, D107, D177, D180; `600-builder-session-design.md` §4.3; `mux-hosted-agents-design.md` §6. Numbered D187 because D179 to D186 are taken on open PRs (#1871, #1872, #1873, #1877).

## D188. #1318: slice design approved; a candidate reaches BBP on `end_turn` + `.lel/submit` + non-empty diff

**Decision.** Nano approves `1318-builder-launch-slices.md` (S1 to S6, with D187's defaults) and picks option a for how a builder's candidate reaches BBP. After the turn, orch posts the diff and candidate under the builder's seat only when all three hold: the stop reason is `end_turn`, the builder wrote the submit marker `.lel/submit` in its worktree, and the diff is non-empty. Otherwise orch posts nothing, nothing is debited, and the session ends `failed`. This closes the §5 point that blocked S5.
**Why.** The marker tells a deliberate submission apart from a builder that gave up, so half-done work never becomes a debited candidate (600 design §4 step 7). orch already decides what reaches the board (D104), and option a adds no tool surface before the #726 gateway.
**Rejected.** b: post on any `end_turn` with a non-empty diff, even when the builder gave up. c: a BBP submit tool offered to the agent over ACP (an MCP server in `session/new`), which means more surface to build and test in v0. "Not yet, I have changes".
**Tag.** [stated] · remind-me: mem_22f4ae32277a47aeb0ba09fa4deed541
**Key.** lel:1318:design-approved-candidate-submit-marker
**Source.** Nano, decision card in the #600 project thread, message `cmsg_01WgyiM31RsSnZTgNuPX2VE48sBVZYhJPE5kniVhcHSwk1`, tapped 2026-11-25T17:26:33Z: "Approve, marker + diff (a)". The question was "Approve the #1318 design, and how should a builder's candidate reach BBP?" This satisfies D25 for #1318. Review, merge and ask-first gates (the new public surface in §5) still apply per PR. Relates to D66, D104, D177, D187. Numbered D188 because D179 to D187 are taken on open PRs (#1871, #1872, #1873, #1877, #1880).

## D189. #1318 S5 `rusty_orch builder run` implementation defaults

**Decision.** Inside the approved S5 (D188, `1318-builder-launch-slices.md` §S5):
1. **Flags.** Beyond `<config> --bbp --dir --task --claim --state`: `--repo`, `--base`, `--cgroup-parent` (a delegated cgroup dir holding the `lel-store-<scope>` name), `--slots`, `--mux-ctl`, optional `--mux-socket`. No orch config schema change. `--base` is the caller-passed task baseline (the protected set's `baseline`) until 600 §4 step 2's claim-base rule is coded, then it becomes optional. The flags ride the command's existing ask-first note in the PR.
2. **Holder deadline.** `--deadline-ms` = now + `builder_wall_secs` + 60 s grace + 30 s margin, so orch's end path (term, grace, `cgroup.kill`, `release`) always runs first and the holder's kill stays the backstop for a dead orch (§S5 step 6).
3. **fd 4 to stdio.** Jail program `/bin/sh` with `-c 'exec claude-code-acp <&4 >&4 4>&-'`; stderr stays on the pty; `/bin` and `/usr` in read roots. Closing fd 4 keeps the agent's tool subprocesses off the ACP channel. `lel-jail` is unchanged.
4. **Recover.** `builder run` does not call `orch_lens::builder::recover`; #1320's loop owns it, since a sibling `builder run` (D167, `builders_per_claim` 2) would be aborted. A crashed run's row stays `running` and counts toward `max_live_builders` until then.
5. **Prompt.** A short built-in prompt: claim id and text, the worktree, "build it; run the visible tests as often as you like; when it is ready write `.lel/submit` and end your turn; to give up, end your turn without it". `.lel/` is excluded from the posted diff. Failing-profile names (600 §4 Retries) are added when the card carries them.
6. **Seat and posts.** Through `bbp mcp` with `BBP_PRINCIPAL=claude-builder` (the agent file's id; it must be the task's assigned builder seat, addendum C-R1) and `BBP_SESSION`, as lenses do. Diff then candidate, op ids `builder-<claim>-<n>-diff` and `builder-<claim>-<n>-candidate` (`n` is unique per claim from `admit`), so a lost answer replays. Diff: `git add -A` excluding `.lel`, then `git diff --cached --binary <base>`.
7. **Store.** Each step opens the store briefly (load, replace this row, save), retrying briefly on `DirLock` `Held`; admission is one such step. Rows saved at admitted, running and ended.
**Why.** Each is implementation detail inside the approved design and the most reversible choice: no config schema, BBP or merged-crate change, and the holder deadline keeps the design's stated order.
**Rejected.** Deadline at exactly the wall (the holder kill would always beat orch's end path). Teaching `lel-jail` to dup fd 4 onto 0/1 (a change to merged `orch-jail` for what a wrapper does). Calling `recover` at startup (aborts a live sibling). New orch config fields for the launcher paths.
**Tag.** [default] · remind-me: mem_f09b470e92384f13befd1e1adce9a0ed
**Key.** lel:1318:s5-builder-run-defaults
**Source.** Caller question from the #1318 S5 implementation, 2026-11-25; `1318-builder-launch-slices.md` §S5; D104, D167, D177, D187, D188; addendum C-R1. Numbered D189 because D179 to D188 are taken on open PRs (#1871, #1872, #1873, #1877, #1880).

## D196. #724: the redrawn `factory-map.svg` is accepted as the Factory map for now

**Decision.** `docs/projects/let-em-loose/factory-map.svg`, redrawn from card #724's description of what changed (Q45's interim choice) in PR #1876, is accepted as #724's Factory map for now. The original Factory map stays untouched. "For now": a later redraw, or the 2026-11-04 voice-chat source SVG if it is recovered, may replace it without a new decision on intent. This settles the drawing only; CI, review by `dottiusmaximus` and the merge rules still apply to PR #1876.
**Why.** The source SVG from the 2026-11-04 voice chat was not reachable from a repo session; Nano reviewed the redraw on the PR and found it good enough.
**Rejected.** Waiting for the source SVG before landing #724's map.
**Tag.** [stated] · remind-me: mem_b5e76a2c6dde43489fec5e501929dd57
**Key.** lel:724:factory-map-redraw-accepted
**Source.** Nano, project thread message `cmsg_01WgyiM31RsSnZTgNuPX2VE4YM1e34fpJeXfgbUJqq3Mf5`, 2026-11-25T20:13:53Z: "Goood enough for now", after reviewing the drawing on PR #1876. Relayed by the caller; the message was not read. Resolves OPEN_QUESTIONS Q45. Numbered D196 because D177 to D195 are taken on `main` and open branches.

## D197. #1318: runbook defaults for the D167 toy-claim run

**Decision.** Inside the approved design (`1318-builder-launch-slices.md` §4, D188) and D167's approved run:
1. **Host and code.** BaileyAi (D53; LXC 107 was dropped there), as `baileyrd` (`same_user` v0, D161, D166). Only from merged `main` at a recorded sha: S1 to S6 merge first. `bbp`, `rusty_orch`, `lel-jail` and `rusty-mux-ctl` from that sha go to `/opt/lel/<sha>/bin` without flipping `/opt/lel/current`, so the inbox board's `bbp` and the 1092 drain rule are untouched; the script passes full paths.
2. **Directories.** Its own BBP dir, orch state, slots dir and toy repo under `~baileyrd` (for example `~/toy-1318/`). `/srv/lel/bbp` is `orch-runner` 0700 and refused to `baileyrd` (`1092-deploy.sh`), so nothing under `/srv/lel` changes and the Mill Board inbox is not involved.
3. **Repo, claim, task.** A fresh throwaway local git repo, not `dedup-manager` (#1234 serves #1320, which is not approved). Shell only, no external dependencies (empty mirror, D187 item 4), erosion off (D45 opt-out). Brief, roster (`architect`, `claude-builder` assigned as the builder seat, C-R1) and profiles are written inline as `1166-smoke-run.sh` does. The claim is a small fixture (D146), for example a `sweep --dry-run DIR DAYS` that lists and deletes nothing, posted by the script as `architect` through `bbp mcp` as `1166-seed-inbox.sh` does. No lens run.
4. **Two builders.** Two concurrent `builder run` invocations on the one claim. `admit` refuses a new builder once the claim has a live candidate, so run one after the other only the first would build. Config `builders_per_claim` 2, `max_live_builders` at least 2, slot capacity 2.
5. **Fail closed before any paid call.** The assertion entry (`provider` claude, `account` equal to what `claude auth status` reports, `checked` within the 30 days, D167); `claude` logged in; `claude-code-acp` resolvable from the jail's read roots (the script never installs it: Nano installs the pinned npm package for his user, and the script records the version); Nano's mux server running under his systemd user manager (`user@<uid>.service`), so `lel-store-<scope>` can be made there with `Delegate=yes` and no root write; `lel-jail` and Landlock present; `bbp verify` clean. Any `sudo` step is printed for Nano, never run by the script.
6. **Result.** Both printed session rows, both `acp.log`s, `bbp card`, `bbp why --claim` and `bbp verify` kept under the run dir. The run record goes into a committed doc by PR, plus a remind-me fact and a comment on card #1318. Launch pass: both rows ended `stored` or `failed` by D188's rule (none left `running` or `aborted`), `acp.log` renders, cgroups empty, slots released, verify clean. A stored candidate is reported, not required. Whether #1320 then proceeds stays Nano's call (D167).
7. **Docs.** No separate design note: script, prompt and run doc in one PR, as 1092 did. Committing them in the repo satisfies D94; a copy in `/mnt/project-files/` is optional.
**Why.** Each is the most reversible choice inside an approved design and an approved run: no `current` flip, no `/srv/lel` change, no persistent root write, no repo for an unapproved card, and the one paid run spent on reviewed code.
**Rejected.** Running from an unmerged branch (spends the one run on unreviewed code). Opening `/srv/lel/bbp` to `baileyrd` (undoes the 1092 separation). Using `dedup-manager`. Sequential builders. A `sudo` cgroup step baked into the script.
**Drift.** `1318-builder-launch-slices.md` §4 says the `orch-runner` account isn't created in v0; `1092-deploy.sh` created it. Harmless here (the run is as `baileyrd`). `1092-deploy-layout.md`'s "mux runs as `orch-runner`" is superseded for v0 by D161.
**Tag.** [default] · remind-me: mem_9fffb39370e843afbe00fb627cf7cd0c
**Key.** lel:1318:toy-run-runbook-defaults
**Source.** Caller question from the #1318 thread, 2026-11-25; D53, D161, D166, D167, D177, D187, D188, D189; `1318-builder-launch-slices.md` §4–§5; `1092-deploy.sh`; `1166-smoke-run.sh`; `orch-lens` `builder::admit`. Numbered D197 because D190 to D196 are taken on open PRs.

## D198. #1416 slice 2: claim field bindings, stage strip derivation rule, brief text as a plain input

**Decision.** (1) The LEL tab binds to the merged `rusty_bbp::claims::ClaimView` names (`id, text, domains, status, score, accept_at, confidence, epoch, spent, budget, deps, candidates, sole_candidate, human_touched, holdout_due, failing, intent{current,proven_at}`). Ids are plain integers on the wire, `status` is PascalCase, and `intent` is absent until the intent is first revised. Parsing ignores unknown fields (`evidence`, `tests_changed`, `endorsement`) and defaults `accept_at`, `human_touched`, `holdout_due` and `intent` when absent. `evidence` is parsed in the slice that shows it (D58 top-two items). (2) Stage strip, derived per snapshot with no stored state. A claim is live when its status is Open, Accepted or Escalated. Intent is done as soon as the task has any claim (the brief text is not needed: it has no source until D173). Skeletons is done when a live claim has a candidate (`current` set: the builder's stored candidate; `candidates` lists a question's answer claims, not skeletons, and only feeds the stuck-question display). Under attack is done when at least one claim is Accepted and none is Open or Escalated. The strip never contradicts itself: a later stage done marks the earlier ones done, and exactly one of the first four stages is current (the first not done). Shadow run is the current stage once Under attack is done and is never shown done: the human's real-drive reality check leaves no BBP fact. Living app is always pending, labelled "not built" (same as the Q41 undo log). With no claims, Intent is current (a task with only dropped or void claims has Skeletons current) and the tab shows "new, gathering". Each stage shows text plus glyph, no animation (gui D55). (3) Slice 2 takes the brief text as a plain input (`Option<String>`). The Mill Board read endpoint that serves brief text is part of the gated API PR (D173, Q64) and its shape waits.
**Why.** The names come from the merged struct; the stage rule uses only claim facts D116 allows and cannot claim a shadow run happened. A plain-text input keeps slice 2 testable on fixtures.
**Rejected.** A stage field in BBP or orch (D116). Marking Shadow run done from a claim domain name nobody defined. Reading `candidates` as skeletons and Intent pending without a brief (both corrected on review of PR #1896). Fetching the brief artifact from rusty_term (no read path exists on the desktop).
**Tag.** [default] · remind-me: mem_0d5e5a974ebd43479d6d75fcf6faeed8
**Key.** lel:1416:lel-tab-slice2-bindings-stage-rule-brief-input
**Source.** Caller question on #1416 slice 2 (Q9 of `1416-lel-tab-slice-plan.md`), 2026-11-25; `rusty_bbp` `src/claims.rs` `ClaimView`, `IntentView`, `EvidenceView`; `rusty_mill_board` `src/inbox.rs` (`brief` is an artifact id, claim JSON sample); D116, D173, D174; README Phases 2 to 5. Note: "D57" in the plan is gui-design D57, not this log's D57.

## D199. #1318: read-only `rusty_orch builder sessions` command for the toy-run verdict is approved

**Decision.** A small PR adds `rusty_orch builder sessions <config> --dir <bbp> --task <t> --state <dir> [--claim <id>]`. It is read-only: it takes the orch store dir lock and prints the saved builder session rows as JSON, one row per session in the `builder::row` shape without notes. It exits nonzero if the store can't be opened or read. #1894 (the D167 toy-run runbook, D197) stacks on it, and its verdict checks those rows. The approval covers this one command only. Any other new `rusty_orch` command or flag is still a public API change to ask Nano about first.
**Why.** The toy-run verdict has to check the stored builder_session rows (D177, D188). A read-only printer is the smallest surface that lets the runbook script check them without opening the store itself. Because it adds a public command, it is on the ask-first list and needed Nano's approval.
**Rejected.** Having the #1894 script read `builder-sessions.mmap` directly. A wider query or admin command.
**Tag.** [stated] · remind-me: mem_bf939a8321774a30a361cab316004035
**Key.** lel:1318:builder-sessions-reader
**Source.** Nano tapped option a "Approve it as proposed" on the decision card in the #600 project thread, message `cmsg_01WgyiM31RsSnZTgNuPX2VE4Gttb7wZhFF2cKQc3F6PYHg`, 2026-11-26T12:38:59Z. The card asked "Approve a read-only `rusty_orch builder sessions` command for the toy-run check?" Option a read: "A small PR adds a command that prints the saved builder session rows as JSON. #1894 stacks on it and its verdict checks those rows." The command shape comes from the let-em-loose-expert escalation in the #1318 thread. Related: D167, D177, D188, D197.

## D201. #705: SlopCodeBench spike design approved; Phase A starts now, options O1–O3 a, pre-registered rules; Phase B spend not approved

**Decision.** Nano approved `705-slopcodebench-spike-design.md` as written at PR #1905 head `eee52856`. Approval covers:
- **Phase A starts now, ahead of #1320.** That means the `rusty_erosion` Python adapter, then scoring and Spearman cross-validation on SCB's 196 reference-solution checkpoints. It costs $0 and makes no model calls. This lifts D164's "other bbp_factory Backlog cards later" for #705 only; D164 stands for every other card.
- **O1 a:** the Phase A sample is SCB reference solutions only. The ~30 public Python repo histories are not in scope.
- **O2 a:** Phase B, when it runs, has a factory arm and a bare-Claude control arm.
- **O3 a:** D44 scheduled cleanups are off in the factory arm, matching the paper.
- **The pre-registered rules in design §3.** In A.4 these are: ρ ≥ 0.6 on levels and ≥ 75% delta sign agreement for concentration against erosion, and ρ ≥ 0.5 for duplication against clone share. In Phase B they are the evidence rule, the tie margins (−0.005 erosion, −0.003 verbosity), the functional gate, and the first-match verdict order.

**Not approved:** the Phase B paid run and its ceiling. D134 stands, and design §5.7 brings Phase B back as its own ask after #1320 has run and Phase A has reported. That ask may revisit O2, O3 and the Phase B subset.
**Why.** Phase A is free and checks the erosion metric (D43, D45) against an outside benchmark before the factory relies on it. Nano's "Approve" answered a message whose asks 1, 3 and 4 were: approve the plan (which starts Phase A now); three choices, each with a stated recommendation of a; and the §3 rules. The design he approved recommends a for all three.
**Rejected.** O1 b (also public repo histories), O2 b (factory only, against the paper's aggregates), O3 b/c (cleanups on, or as a third arm).
**Tag.** [stated] · remind-me: mem_675eac0e01a44aa3a03acd900077d6ca
**Key.** lel:705:spike-design-approved
**Source.** Nano, Let Em Loose project thread "Spike SlopCodeBench against the factory", message `cmsg_01WgyiM31RsSnZTgNuPX2VE4UTNJasKiZJj1PzCwBg4Jqp`, 2026-11-26T14:08:07Z: "Approve and ok", answering `cmsg_01WgyiM31RsSnZTgNuPX2VE4Vx1ji78992yPg2feUNXe9c`. Design revised after Nano's PR #1905 review comments 7193376881 and 7193529801 (exhaustive verdict, evidence rule, functional gate). The O1–O3 choices are read from his approval of a design and a message that both recommend a; nothing he wrote names the options one by one. Relates to D37, D44, D45, D52, D64, D134, D164, D188. Numbered D201 because D200 is taken on branch `claude/project-thread-o7o32u` (#432).

## D202. #705: `tree-sitter-python` 0.25 added to `rusty_erosion` (new `Cargo.lock` entry)

**Decision.** `rusty_erosion` may depend on `tree-sitter-python` 0.25, the version already pinned in the workspace `Cargo.toml`, for the #705 Phase A Python adapter (`adapter/python.rs`). This adds a new entry to the root `Cargo.lock`. The approval covers this one crate in this one crate's manifest. Any other dependency, or any version bump, is still ask-first.
**Why.** Dependency additions are on Nano's ask-first list. D45 and D52 anticipated a Python adapter "when a real task needs it", and #705 is that task.
**Rejected.** Porting SCB problems to Rust, which would lose comparability with the paper (card default, remind-me `mem_fe2e758185bb4ce69509d5b2a258da11`).
**Tag.** [stated] · remind-me: mem_44ae546553c64bafb824e3255b9c8d5b
**Key.** lel:705:tree-sitter-python-dep
**Source.** Nano, Let Em Loose project thread "Spike SlopCodeBench against the factory", message `cmsg_01WgyiM31RsSnZTgNuPX2VE4UTNJasKiZJj1PzCwBg4Jqp`, 2026-11-26T14:08:07Z: "Approve and ok", answering `cmsg_01WgyiM31RsSnZTgNuPX2VE4Vx1ji78992yPg2feUNXe9c`; "ok" answers ask 2. Relates to D45, D52, D201. Numbered D202 after D201.

## D203. #432 Codex session capture: provider-blind log scan, refuse the resume turn when no id was captured

**Decision.** These defaults hold until Nano approves the #432 design. (1) The provider-blind moderator captures Codex's session id by scanning each session launcher's `turn-N.log`. No `Launcher` field names the provider. The parser accepts the first JSON line whose top-level `type` is `thread.started` (UUID `thread_id`), and only if it comes before any `item.*` or `turn.*` event. It does not require line 1, because `turn-N.log` also takes the harness's stderr and the broker log (`moderator.rs` `spawn`). (2) If the first turn exits before an id is captured, the `.started` marker stays and the next (resume) turn is refused.
**Why.** There is no launcher config schema change, and Claude's stream never emits `thread.started`. A literal line-1 rule would miss the id behind a stderr or broker line. Refusing never silently forgets a conversation that may exist. Each choice can be reversed in one PR.
**Rejected.** A `Launcher` provider field (a config schema change). A strict line-1 rule. Deleting the marker so the turn starts fresh.
**Tag.** [default] · remind-me: mem_30f145c0fb2e4e10b0e89e7a86f79031
**Key.** lel:432:codex-session-capture-defaults
**Source.** Caller question from the #432 design thread, 2026-11-26; `432-codex-session-resume-design.md` §2; `rusty_bbp_host` `src/moderator.rs` `spawn`, `src/launchers.rs` `run`; Nano's deferral, remind-me `mem_489a8411814648ab95c7e9661c7f70ad`. Numbered D203 (was D199): main took D199 for #1318, and open PR #1905 holds D201 and D202. Renumbered at Nano's request (baileyrd GitHub comment 7195028868 on PR #1904, 2026-11-26).

## D204. #432 design and `BBP_PROVIDER_SESSION` approved; build waits until #600 lands

**Decision.** Nano approves the #432 Codex session resume design (`432-codex-session-resume-design.md`, PR #1904). The approval includes the new launcher env var `BBP_PROVIDER_SESSION`, the additive public launcher contract that Q66 flagged as ask-first. Code waits until the #600 builder work lands, following D164's order. This satisfies D25 for #432. The capture defaults stay in D203. Review, merge and the other ask-first gates still apply to the build PR.
**Why.** No Let Em Loose v0 path uses a Codex session (D8, D64), and D164 released builder sessions (#1402, #600) first.
**Rejected.** Approve and build now. Park the card. Change the design.
**Tag.** [stated] · remind-me: mem_489a43a7e3194f5198c1fbc59032e132
**Key.** lel:432:design-approved-build-after-600
**Source.** Nano tapped "Approve, build after #600" ("Design and BBP_PROVIDER_SESSION approved; code waits until the #600 builder work lands (D164 order).") on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE45mV9XoArWETD2NMavEjbEy` in the Let Em Loose project thread "Build BBP Codex session resume" (`cmsg_01WgyiM31RsSnZTgNuPX2VE4KGZwc1M3KXuPWKygNkYSfd`), 2026-11-26 13:56Z. The coordinator relayed the tap; the card and its options were read. Resolves OPEN_QUESTIONS Q66. Numbered D204 (was D200) for the same reason. D203 and D204 were checked free on main and in every open PR on 2026-11-26.

## D208. #705: Phase B paid run approved, 11 checkpoints, factory vs bare Claude CLI control, D44 cleanups off, $170 shadow ceiling, after #1320; supersedes D134 and D201's "not approved" for this run only

**Decision.** Nano approves ONE #705 Phase B paid run as `705-slopcodebench-spike-design.md` §3 Phase B describes it: the 11-checkpoint subset (`dag_execution` 3, `file_backup` 4, `dynamic_buffer` 4), a factory arm against a bare Claude CLI control arm (O2 a restated), and D44 scheduled cleanups off in the factory arm (O3 a restated). The run starts once #1320 has landed and stops at $170 shadow dollars, the design §4 expected total. This supersedes D134, and D201's "Phase B spend not approved", for this one run only; D134 stands for everything else. A rerun, another arm (O3 c included), a different subset or a higher ceiling is ask-first again.
**Why.** Design §5.7 and §7 brought Phase B back as its own ask after #1320 and the Phase A report, restating O2 and O3. Phase A has reported (PR #1908: concentration ρ 0.950, duplication ρ 0.636, both rules pass). The option Nano tapped names the subset, both arms, cleanups off, the #1320 wait and the ceiling.
**Rejected.** The card's other options (not read here). Factory only (O2 b). Cleanups on or as a third arm (O3 b/c).
**Tag.** [stated] · remind-me: mem_5d920b043455499ca146c2e1d9b1b330
**Key.** lel:705:phase-b-paid-run-approved
**Source.** Nano tapped "Phase B, ceiling $170" ("11 checkpoints, factory vs bare Claude CLI control, D44 cleanups off. It runs once #1320 lands and stops at $170.") on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE47dVhwYiCKtxbkHZhePLhrL` ("Approve the Phase B paid run, and with which spend ceiling?") in the Let Em Loose project thread, 2026-11-26 22:29Z, just after typing "Approved" (`cmsg_01WgyiM31RsSnZTgNuPX2VE4JDNWTtBZdVx9yscSBNTwGV`). Relayed by the #705 thread with the card text. Relates to D37, D38, D44, D64, D134, D140, D167, D188, D201, ADR-0021. Numbered D208 because D205 to D207 are taken on branch `claude/project-thread-82lhr1` (#723).

**Notes.** What the approval does not change:
- The $170 is shadow dollars against subscription quota, not a bill (ADR-0021). Dollar caps (`experiment_usd`, `task_usd`) do not enforce in v0 because the meter charges 0 per call (D140), so the operator stops the run at $170 by tracking shadow dollars.
- The design §4 guards still apply: `task_calls` 60 per checkpoint task, and pause and report to Nano if the first problem uses more than 150 calls or $60 shadow.
- Both arms need the Claude `no_overage` assertion in `/etc/let-em-loose/assertions.json` so the run fails closed (D140, D167).
- SCB's API-key harness is not used (D38, D167).
- The pre-registered rules stay as D201 approved them.
- Review, merge and the other ask-first gates still apply.

## D211. #432: S1 may open as a draft PR before the S0 live Codex check; it leaves draft only with S0's result

**Decision.** D204's wait is met: the #600 builder code on D66's §8 list has merged on main (2053a9b9): #1404 (PR #1874), #1405 (PR #1875), and #1318 S1 to S6 (S5 PR #1889, S6 PR #1890, the sessions reader PRs #1901 and #1903). The D167 toy run and #1320 are runs, not builder work, so #432 doesn't wait for them. S1 may be built and opened as a **draft** PR before S0 has run. It stays draft, with no review requested, until Nano's S0 result is in the PR description: the `thread_id` round-trips into `codex exec resume`, and `-c` is accepted after `resume`. If S0 contradicts either point, S1 is revised before it leaves draft. Parse-level facts from a Codex CLI installed in the cloud container (no login, no API key, no model call), such as `codex exec resume --help` and whether `-c` and `--json` parse after `resume`, may go in the description early, labelled as not the live check.
**Why.** A draft is reversible and gets no review, so the review and merge gate still waits on S0, as the design orders. S0 needs Nano's machine, so drafting first keeps the thread from idling.
**Rejected.** Build nothing until S0 has run (slower, same merged result). Request review before S0 (the card asks for the check before building and for its result in the PR).
**Tag.** [default] · remind-me: mem_9b11499bcae344258d5156e48eb86bf0
**Key.** lel:432:s1-draft-before-s0
**Source.** Caller question from the #432 build thread, 2026-11-27; `432-codex-session-resume-design.md` § Slices; D204; D164; `600-build-plan.md` §7 and §9; `1318-builder-launch-slices.md` §3 and §4; card #432's prompt. Numbered D211 (was D209) because open PRs #1871 (D205 to D207), #1927 (D208), #1930 (D209) and #1931 (D209, D210) hold the numbers before it.

## D185. #723: Nano's "Work cards ... 723" starts the #723 design now

**Decision.** Nano's 2026-11-25 request "Work cards 600, 723, 724, 726, 732, and 1234" means start #723's design now. PR #1871 stays as the #723 design for his review. This supersedes D164's "the packs design (#723, D133, Q46 to Q48) ... stay for later" for #723 only; D164's other holds (#1456 and the other Backlog cards) stand. Building still waits for Nano's approval of the design on the card (D25), and ask-first gates and review/merge rules still apply.
**Why.** Two expert readings of the work request conflicted, so it was put to Nano, and he chose this option.
**Rejected.** b) D164's hold stands for #723. This corrects PR #1873's D180 clause "#723 keeps its own D25 step and D164's hold": the D25 step stays; the D164 hold does not.
**Tag.** [stated] · remind-me: mem_4907327b4535417799f4d127827233d2
**Key.** lel:general:work-cards-2026-11-25
**Source.** Nano tapped "Yes, design now" on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4T4ZHJJtg2RCmKbjJNGfpUU` ("Design lens composition for orch" thread), 2026-11-25T16:00:16Z, question "Did 'Work cards ... 723' mean start #723's design now?", option consequence "PR #1871 stays as the #723 design for your review; building still waits for your approval on the card." Interprets Nano's project chat message `cmsg_01WgyiM31RsSnZTgNuPX2VE4QwG5GgYDSPAb6XKLcSCLq1` (2026-11-25T15:46:29Z). Supersedes D164 for #723 only. Numbered D185 after #1874 (D177 to D179) and #1873 (D180 to D184).

## D186. #723: the composition's project layer is DOMAIN.md plus the manifest, not `.factory/overlay.md`

**Decision.** In the #723 lens composition, the project layer is the target repo's domain pack `DOMAIN.md` (a short digest, loaded every session) plus the manifest Ai Env Manager writes (it lists what to load). The project-expert pack is asked on demand and is not composed into every prompt. `.factory/overlay.md` is not an input. The #723 card body's "overlay" wording and D133 reading 1 ("role + overlay + knowledge") are stale on this point.
**Why.** Nano decided on 2026-11-17 that the project overlay retires and the project layer becomes the expert pack, `DOMAIN.md` and the manifest. That is newer than the card body, and no DECISIONS entry adopted overlays (D135 rejected `overlays/` for lens files), so nothing [stated] or [agreed] is reversed.
**Rejected.** Keeping `.factory/overlay.md` as the domain pack, as the card body says.
**Not settled here.** The same memory also retires INTENT.md. That conflicts with QA.md § intent interview ([stated] card #600, 2026-11-02, "committed unchanged as INTENT.md") and #1234 in `600-build-plan.md`, so it was escalated and is not recorded.
**Tag.** [stated] · remind-me: mem_a8b8311111ec4975b3f986915516e902
**Key.** lel:723:project-layer-domain-pack-not-overlay
**Source.** remind-me `mem_749600d25c4449ee9b617faa1476181c` (tag stated; Nano, claude.ai session, 2026-11-17; a model paraphrase with no message id). Related: `mem_215883a682504a6ebe57d931fb6e5a09` (domain packs are repo-level plus project-level, Nano 2026-11-13), D133. Numbered D186 after D185.

## D205. #723: the lens composition design is approved as written

**Decision.** Nano approved the #723 design in `723-lens-composition-design.md` (PR #1871) as written. This is the D25 approval for #723, so the build may start along the design's slices: a pure composer in orch-lens with fixture-catalog tests, a Factory catalog adapter, `lens run` switched behind config (off by default; prompts unchanged when off), and a separate Factory PR for `domains.toml`. BBP is unchanged. Ask-first gates (BBP schema, public API, dependency bumps, paid calls, deployments) and the review/merge rules still apply.
**Why.** He concurred with the request to approve the design and with its two recommendations (D206, D207).
**Rejected.** Building before approval (D25).
**Tag.** [stated] · remind-me: mem_dde248de46a5408e982471749f54d6f3
**Key.** lel:723:design-approved
**Source.** Nano, thread "Design lens composition for orch", message `cmsg_01WgyiM31RsSnZTgNuPX2VE49wxaDgTxaYrjqV9GwJfJeE`, 2026-11-26T22:19:47Z, verbatim: "Concur with recommendations", answering `cmsg_01WgyiM31RsSnZTgNuPX2VE41WimMRPL5nxi6QqDxiBivo` (2026-11-25), which asked his OK on the #723 design in PR #1871 and his answers to Q48 and Q46 with the recommendations recorded here. Follows D185. Numbered D205 after main's D204.

## D206. #723 / Q48: one role set for orch; the lens is the role

**Decision.** Factory's workflow roles and the board lenses are one set of roles for orch. The lens is the role (D133). Factory role files give only ground rules, and Factory's gated pipeline stays outside orch. Closes Q48 with option a.
**Why.** It matches D133 and the card's "drop the pipeline and gates", and changes nothing in Factory's own pipeline.
**Rejected.** b) two sets, both composed by orch; c) retiring Factory workflow roles altogether.
**Tag.** [stated] · remind-me: mem_fc7c789f8fef4395a3eac9eeabe56217
**Key.** lel:723:one-role-set-lens-is-role
**Source.** Nano, thread "Design lens composition for orch", message `cmsg_01WgyiM31RsSnZTgNuPX2VE49wxaDgTxaYrjqV9GwJfJeE`, 2026-11-26T22:19:47Z, verbatim: "Concur with recommendations", answering `cmsg_01WgyiM31RsSnZTgNuPX2VE41WimMRPL5nxi6QqDxiBivo` (2026-11-25), which asked his OK on the #723 design in PR #1871 and his answers to Q48 and Q46 with the recommendations recorded here. Numbered D206 after D205.

## D207. #723 / Q46: knowledge and standards packs stay in Factory, read through a catalog adapter

**Decision.** The composer reads knowledge and standards from Factory `knowledge/` and `standards/` through a catalog adapter. Lens files stay in Factory `lenses/` (D135), and `DOMAIN.md` stays in the target repo (D186). Closes Q46 with option a.
**Why.** Factory is the source of truth (D19), and a later move only needs a new adapter.
**Rejected.** b) a pack catalog in `baileyrd/pack-validation`; c) copies in each repo under `.agents/packs/`.
**Tag.** [stated] · remind-me: mem_00d0bc4a13804023a51fbf894ccfba09
**Key.** lel:723:packs-in-factory-via-adapter
**Source.** Nano, thread "Design lens composition for orch", message `cmsg_01WgyiM31RsSnZTgNuPX2VE49wxaDgTxaYrjqV9GwJfJeE`, 2026-11-26T22:19:47Z, verbatim: "Concur with recommendations", answering `cmsg_01WgyiM31RsSnZTgNuPX2VE41WimMRPL5nxi6QqDxiBivo` (2026-11-25), which asked his OK on the #723 design in PR #1871 and his answers to Q48 and Q46 with the recommendations recorded here. Numbered D207 after D206.
## D209. #1382: the token mint lives in a new sans-IO crate `orch-token`; orch-bbp writes the token file and `jail.json` slot

**Decision.** Inside the approved #726 design (726-sandbox-design.md §2, D180), #1382's minter is a new sans-IO crate `crates/apps/rusty_orch/crates/orch-token`: it turns the §2 claims and a signing key into an ES256 JWT (`kid`, `jti`, `exp`) and gives the JWKS entry for the public key, using the workspace's vendored `jsonwebtoken` (no new workspace dependency). orch-bbp, which launches builders, calls it and writes the token file and the existing `jail.json` `token` {`file`, `var`} slot (D107). This settles placement only; build order still follows §10 ("#1382 last") and the card's "Waits on" unless Nano says otherwise. Nano confirmed that order in D212. D232 corrects where the token is written: builders launch from rusty_orch's `builder/live.rs`, not orch-bbp.
**Why.** orch-jail builds `lel-jail`, the binary that runs inside the sandbox, so it must not link signing code; a separate sans-IO crate is the most reversible split and can be tested alone against the gateway's `FileJwks`.
**Rejected.** A module in orch-jail (signing code in the jailed binary). A module inside orch-bbp's lib (mixes I/O and the pure mint).
**Tag.** [default] · remind-me: mem_23e81baeef6e4ed4a733c14c0cc365a1
**Key.** lel:1382:mint-crate-layout
**Source.** Let Em Loose expert, 2026-11-27, answering the #1382 thread's crate question; 726-sandbox-design.md §2 and §10 (PR #1873, D180); `orch-jail/src/lib.rs`, `orch-jail/src/launch.rs`. Numbered D209 because D205 to D208 are taken on open PRs (#1871, #1927).

## D212. #1382: code waits for the gateway cards #1375-#1379; only the slice plan merges now

**Decision.** #1382's token mint is not built ahead of the approved order. Only the slice plan (PR #1930) merges now; #1382 code starts when the gateway cards #1375-#1379 land, as 726-sandbox-design.md §10 ("#1382 last", D180) says. D209's crate placement is unchanged.
**Why.** Nano kept the approved order: nothing consumes a token before the gateway, so building the minter early buys nothing.
**Rejected.** Building the mint now, ahead of §10.
**Tag.** [stated] · remind-me: mem_a9952c1bcd964445b645426c843bac3a
**Key.** lel:1382:build-after-gateway-cards
**Source.** Nano tapped option a "Wait for #1375-#1379" ("Only the slice plan merges now. Code starts when the gateway cards land, as the approved order says.") on decision card `cmsg_014AqbZs58L565hMV2pFkCX546kxWjy74njHksp6qNKnci` in the Rusty BBP_SWF thread "Route jailed agent tools through gateway" (`cmsg_014AqbZs58L565hMV2pFkCX5UApVszPE7rf26gn9xJeNYk`), 2026-11-27T02:00:47Z. Confirms D180 §10; reverses nothing. Numbered D212 because D205 to D211 are taken on open PRs.

## D213. #1551: the D132 guard admits `verify` beside `inbox` and `human`, same `--dir` rules

**Decision.** For the #1551 claim-log anchor, `mill-board-bbp-guard` admits `verify` as a third verb. The rules D132 sets for the other two apply unchanged: `--dir /srv/lel/bbp` exactly as `bbp_cli.rs` gives it, and any further `--dir` refused. `--task` is checked as for `inbox`, and `--expect` is accepted only as 64 lowercase hex characters. Changing the guard on BaileyAi needs both of two separate approvals from Nano: his approval of the #1551 design (D25), and his own authorisation of this host change. D131's M1 authorisation does not cover it, and deploying on BaileyAi stays ask-first (D128), so design approval alone does not allow it.
**Why.** `bbp verify` never modifies the log (D70) and stays on the one directory. The verb list is the `[default]` half of D132 (mechanism), so widening it reverses no `[stated]` entry, and narrowing it back is one line.
**Rejected.** A second guard script for `verify` (two doors to keep in step). Letting the board read the log itself (D35, ADR-0003).
**Tag.** [default] · remind-me: mem_6027e64884264d3db58c9f1fc98b9039
**Key.** lel:1551:guard-admits-verify
**Source.** let-em-loose-expert, 2026-11-27, open question 2 of the #1551 design draft (`1551-claim-log-anchor-design.md`). Numbered D213 because D205-D212 are taken in open PRs #1871, #1927, #1930 and #1932.
**Correction.** 2026-11-27: the first text let the deploy wait on design approval only. PR #1931 review comment 4722964069 found that D131 does not cover this host change and D128 keeps BaileyAi deployment ask-first, so the Decision now requires a separate host-change authorisation as well. Amended in place because D213 has not merged.

## D214. #1551: the anchor timer `MILL_BOARD_BBP_ANCHOR_SECS` is off unless set; BaileyAi sets 900 only after design approval and host authorisation

**Decision.** The board's anchor timer `MILL_BOARD_BBP_ANCHOR_SECS` is off when it is unset or 0. The BaileyAi inbox board's `board.env` sets it to 900 only when Nano has given both of two separate approvals: approval of the #1551 design (D25), and his own authorisation of this host change. D131's M1 authorisation does not cover it, and deploying on BaileyAi stays ask-first (D128). A task is anchored only when its head has changed since the last trusted anchor.
**Why.** Off by default leaves every other board (the live board, tests) unchanged. 900 s bounds the rewrite window to 15 minutes, at a cost of one read-only `bbp verify` per linked task per tick and at most one comment. The value is a config line.
**Rejected.** On by default (changes boards that serve no BBP inbox). Anchoring only on task close (leaves a whole running task unpinned).
**Tag.** [default] · remind-me: mem_90b3b02e5e0c449faedeaf360e14fb7a
**Key.** lel:1551:anchor-timer-default
**Source.** let-em-loose-expert, 2026-11-27, open question 3 of the #1551 design draft.
**Correction.** 2026-11-27: the first text set 900 once the design was approved. PR #1931 review comment 4722964069 found that D131 does not cover this host change and D128 keeps BaileyAi deployment ask-first, so setting the timer now also needs Nano's separate host-change authorisation. Title amended to match. Amended in place because D214 has not merged.

## D215. #1551: the claim-log anchor lives on the BaileyAi inbox board only; an off-machine copy waits for outside agents

**Decision.** The #1551 claim-log anchors live on the BaileyAi inbox board only. They cover the harness running as `orch-runner`; root on BaileyAi is out of reach of this anchor for now. An off-machine copy (remind-me or the live board) is added when outside or untrusted agents join, the same trigger D67 set for signing. This answers open question 1 of the design only; the #1551 design itself still waits for Nano's approval (D25).
**Why.** Board only needs no new service, credential or network path on BaileyAi. Mirroring off the machine now would put an outside-service write credential on BaileyAi before any agent it guards against exists.
**Rejected.** Board only with root permanently out of scope. Mirroring every anchor off the machine now.
**Tag.** [stated] · remind-me: mem_6414975e1d8b47ebaa44896a24e06b11
**Key.** lel:1551:anchor-scope-board-only
**Source.** Nano tapped option A "Board only now, off-machine later" ("Anchors live on the BaileyAi inbox board; an off-machine copy is added when outside or untrusted agents join (same trigger as signing, D67).") on decision card `cmsg_014AqbZs58L565hMV2pFkCX5VRL4NsvujwKGSGMfNRddCq` ("Should the claim-log anchor also cover root on BaileyAi?") in thread `cmsg_014AqbZs58L565hMV2pFkCX5Sbwcxao75k9mf44RJQgK4Z` (project Rusty BBP_SWF), 2026-11-27T02:00:38Z. Relayed by the #1551 design thread. Option c of the design's open question 1. Numbered D215 because D205-D212 are taken in open PRs #1871, #1927, #1930 and #1932.

## D216. #1414: `rusty_orch lens why` output joins `bbp why --claim` steps to lens_record jobs; model and cost not reported yet (Q67)

**Decision.** `rusty_orch lens why --bbp B --dir D --task T --claim N --state S [--at REV]` prints one JSON line: the `bbp why --claim` History object, where each step whose msg is in the items of an orch-store `lens_record` row gains `"job": {"lens", "epoch", "look_harder", "unsure"}`; a step no orch job posted has no `job` key. Model and cost are not reported: `LensRecordRecord::v1` stores neither, and the meter is per-task spend only. Adding them is an orch-store schema change, open as OPEN_QUESTIONS Q67. The command is in D58's approved list (`rusty_orch lens why`), so it needs no new-command approval, unlike D111 or D117, which D58 did not list. Flags and output shape are build detail.
**Why.** It uses only data orch already stores. An absent `job` key leaves nothing to remove later, and model and cost can be added to the object once Q67 is decided.
**Rejected.** A `lens_record` v2 with model and cost now (schema change, ask-first: Q67). Reading the model from the current lens config binding (wrong once the binding changes).
**Tag.** [default] · remind-me: mem_6cb63b0c9e5e4a1b8e9848a019d451ee
**Key.** lel:1414:lens-why-shape
**Source.** let-em-loose-expert, 2026-11-27, answering the #1414/#1415 build thread; D58, D92, 599-build-plan.md §5, `crates/apps/rusty_orch/crates/orch-store/src/lens_records.rs`, `meters.rs`. Numbered D216 from the D216-D219 range the coordinator reserved for this thread on 2026-11-27 (D205-D215 are in open PRs #1871, #1927, #1930, #1931 and #1932).

## D217. #1415: `bbp canary` prints a profile report on a resolved ref; orch `Canary` adapter keys failures `canary:<sha>:<profile>`; $0, runs under any `watch_usd`

**Decision.** Host: `bbp canary --dir D --task T --repo-path P --work W --ref REF --profile NAME` resolves REF to a sha, runs only the named profile from the task's frozen profile set on a clean sandboxed checkout through `runner::isolated_baseline` (the #598 baseline runner), prints a Baseline-shaped JSON report, and writes nothing to the task. The task must be open; D80 says the human opens the maintenance task. orch: a `Canary` adapter on the `Watch` port calls it. A failing profile is a finding with key `canary:<resolved sha>:<profile>`, slot `canary:<profile>` and domain `regression`, posted through `watch_finding` under D83. So a new failing sha supersedes the previous claim. A green run posts nothing. A host error is an adapter error (reported, the other adapters still run, exit 1). Profiles are test commands with no model calls, so a canary costs $0 and runs whatever `watch_usd` is: the adapter never refuses because of the cap's value. It doesn't read `watch_usd` yet, and its doc comment says so. The card's gate (spend above a zero cap needs Nano's go) is never reached. Deadline: the adapter's process deadline is 3600s and it passes `--budget-secs 3540`; `bbp canary` refuses, starting nothing, when the budget left can't cover the profile's wall limit plus 60s cleanup, checked once up front and again after all setup (baseline lock wait, checkout, test listing, scratch directory), immediately before the sandbox launches (review on PR #1933). On the supported Linux path under normal scheduling, the group `SIGKILL` is sent at least 60s before the budget ends; it can't be caught and the sandbox denies `setsid`/`setpgid`, so no workload survives it even if orch then kills bbp. Reaping and the report are outside that guarantee; the 60s is a reserve for them, not a bound: if they outlast it, orch records a timeout and loses the report, but nothing is orphaned. The sandbox has its own process group and only bbp's wall timer kills it, so orch's deadline must not fire before that kill; after it, it orphans nothing. D58 lists both the host `canary` run on a released ref and the `canary` adapter, so neither needs a new-command approval.
**Why.** A print-only run adds no log or schema change and reuses the existing runner. The key and slot follow D83, and the domain names what the finding is, as `security`, `dependencies` and `platform` do for the other adapters.
**Rejected.** Writing the canary report into the task's log (a log change, and the finding already posts through `watch_finding`). Refusing to run when `watch_usd > 0` (a cap isn't spend). Running a profile from outside the frozen set.
**Tag.** [default] · remind-me: mem_889e191d298a4dfdbddacb84ba2ff139
**Key.** lel:1415:canary-adapter
**Source.** let-em-loose-expert, 2026-11-27, answering the #1414/#1415 build thread; D58, D80, D83, 599-build-plan.md §4 and PR order 4, card #1415, `crates/apps/rusty_orch/crates/rusty_orch/src/watch.rs`, `crates/apps/rusty_bbp_host/src/runner.rs` `isolated_baseline`.

## D218. bbp_factory Backlog cards released to be worked; supersedes D164's "later" and D201's "D164 stands"

**Decision.** Nano: "spin up multiple threads to work cards for bbp_factory cards in backlog". The bbp_factory Backlog cards are released to be worked now. This supersedes D164's "the other `bbp_factory` Backlog cards stay for later" and D201's "D164 stands for every other card". #1414 and #1415, both inside D58's approved #599 design, can move to building. Each card still needs an approved design (D25), and ask-first gates, spending, deployment and review/merge rules still apply. Card-specific decisions stand: D204 (#432 builds after #600) is unchanged, because the message names no cards. #1414's lessons part stays stopped by D58's remind-me gate until Nano answers the additive route fix.
**Why.** This is the newest attributable Nano instruction on the bbp_factory Backlog. The freeze lifted with D164 and the first run has happened, so D164's "later" was the only remaining hold.
**Rejected.** Reading it as overriding card-specific orderings (D204). Reading it as waiving design approval or ask-first gates.
**Tag.** [stated] · remind-me: mem_974c71002f284fdc931e610a011b6bfd
**Key.** lel:general:bbp-factory-backlog-released
**Source.** Nano, project "Rusty BBP_SWF" timeline, message `cmsg_014AqbZs58L565hMV2pFkCX5HkQt8BJtDyHJXBtmvHiQTP`, 2026-11-27T01:51:13Z, read by the expert. Relayed by the coordinator to the #1414/#1415 build thread. Supersedes parts of D164 and D201; relates to D58, D204 and millwright `lel-bbp-backlog-first-run-only`. Numbered D218 from this thread's reserved range D216-D219.

## D219. #1414: additive `project` and `memory_type` on remind-me's POST /api/memories approved; built on a rusty-remind-me card; lessons wait for it

**Decision.** Nano approves an additive public API change in rusty-remind-me. POST /api/memories (`api_add` in `crates/remind_me_api/src/routes.rs`) gains two optional fields, `project` and `memory_type`, which it drops today even though `MemoryAddInput` has `project`. The change is built on a rusty-remind-me board card (Mill Board #1632), in that repo. #1414's lessons (599-build-plan.md §3) are built once it ships. Until then they stay stopped by D58's gate, and #1414's `lens why` (D216) and #1415's canary (D217) go ahead. Review and merge rules in rusty-remind-me apply to the change.
**Why.** The fix is small and additive, and D58 anticipated it when it approved lessons. Lessons need `project` to be scoped to Let Em Loose and `memory_type` to be stored as a `learning`.
**Rejected.** b) Writing lessons with tags only and no `project` (would change plan §3). c) Deferring lessons with no fix.
**Tag.** [stated] · remind-me: mem_599fc0b478d04efd95c7b56a6adb51fe
**Key.** lel:1414:remind-me-add-route-project
**Source.** Nano tapped option A, "Approve, card in remind-me" ("A rusty-remind-me card adds the two optional fields to POST /api/memories; lessons get built once it ships."), on decision card `cmsg_014AqbZs58L565hMV2pFkCX534TuNPPe8jEACb5bJecqGf` in thread `cmsg_014AqbZs58L565hMV2pFkCX5PE69AJuM8XMccee5BsJiwR`, 2026-11-27T02:00:28Z. The coordinator relayed the tap; the expert read the card and its options. The gap was found by the #1414 build thread on rusty-remind-me main (routes.rs lines 308–358). Settles D58's "an additive fix there is flagged then"; relates to D216, D217, D218. Numbered D219 from this thread's reserved range D216-D219.

## D220. #1416: the LEL tab reads claims through a new read-only `bbp claims` verb and Mill Board `lel_claims`/`lel_spend`

**Decision.** Add `bbp claims --dir D --task T [--json yes]` to the host: every claim of a claims task as a JSON array of the `ClaimView` the inbox already prints, in id order, read-only. Mill Board gains two admin-only read ops over it, `lel_claims` (the array, for a task a card links) and `lel_spend` (`[{id, spent, budget}]` derived from the same read, Q42). The root-owned `mill-board-bbp-guard` admits `claims` as well as `inbox|human`, still pinning `--dir`. D173's "no BBP change" is read as "no protocol, log or orch change": the verb is a new host CLI surface, so it was gated.
**Why.** `claim_card` and `claims_delta` are MCP tools that need a session credential; no `bbp` verb prints claims, so the board (D35, D132) had nothing to wrap. A verb keeps the host the only BBP reader and writer.
**Rejected.** A read-only MCP session for the board (a new trust path, bypasses D132); deriving from `show`, `card` and `inbox` (cannot list claims or per-claim spend).
**Tag.** [stated] · Nano chose "Approve verb and guard change" on decision card `cmsg_014f6o52E2iAAAgMm9v8hh1wP41bhUZDR4VAYjba5V7ymT`, 2026-11-27T14:15Z.
**Key.** lel:1416:bbp-claims-verb
**Source.** The #1416 endpoint thread, 2026-11-27; let-em-loose-expert escalation; D35, D132, D168, D173, D174; `rusty_bbp_host` `src/inbox.rs` `claims`; `1092-deploy-layout.md` guard.

## D221. #1416: `bbp claims` prints a plain array of claim views; brief text is not served yet

**Decision.** The verb's output stays a plain array so `lel_map::parse` reads it unchanged. The brief text is not served: `lel_map::Intent.brief` stays `None` until a later change adds it (`--brief yes` printing an object is the option), and the intent version is derived from the claims as `lel_map` already does. There is no `lel_intent` op in this PR.
**Why.** Smallest reversible shape; deferral is safe because the field is already optional.
**Rejected.** An object shape now, which would change the top level of the output before anyone needs it.
**Tag.** [default]
**Key.** lel:1416:claims-verb-shape
**Source.** let-em-loose-expert, 2026-11-27; `lel_map.rs` `Intent`; D220.

## D222. #1416 slice 4: Approve, Reject and Choose are a pure view model over `inbox_act`; the claims, intent and spend endpoints are a separate PR

**Decision.** `gui/lel_act.rs` builds the `inbox_act` arguments from the displayed row: `id`, the displayed `rev` as the fence, and `dry_run: true` first, then the same call with `dry_run: false`. A stale rev is shown and the inbox re-read, never resent. Reject on a whole-task stop needs a reason; Choose must name a candidate; Approve on a taste call is refused ("choose instead"). Approve on an irreversible claim opens the D58 confirm (Cancel focus first, Reject, "Accept claim"; no execution wording). "Try both builds" lays the candidates side by side and launches nothing (Q43 interim). Slice 4 needs only the existing `inbox_list` and `inbox_act`. The new read-only claims, intent and spend endpoints (D173 public API change) stay out of this PR and go in their own, as the slice plan says.
**Why.** The slice plan orders one small PR per slice, and the rusty_term crate has no dependency on the Mill Board. Keeping the action model free of I/O makes the fence rules testable.
**Rejected.** Retrying on a stale rev; bundling the endpoints with the view model.
**Tag.** [default]
**Key.** lel:1416:slice4-actions
**Source.** `1416-lel-tab-slice-plan.md` slices 3-4; D58, D173, D174; `rusty_mill_board` `inbox_act` and `Board::inbox_act` (`stale_rev:` refusal); let-em-loose-expert, 2026-11-27. Nano's 2026-11-27 "1 & 2" (cmsg_014f6o52E2iAAAgMm9v8hh1w7JrZ4XyJ3ufQT3qe7ayEWb) approved the read endpoints; what it answered is not restated in the thread, so no `[stated]` row is written for it. D220 and D221 are left free for the endpoint PR. Numbered D222 because open PRs hold D179-D219.

## D223. #1375-#1378: the gateway's §11 public API and config items are approved as a set

**Decision.** Nano approved as one set the ask-first items of `726-sandbox-design.md` §11 that #1375-#1378 need: (1) #1375: `rusty_mcp_server` binds each session to the principal that created it, and any other principal or none gets the unknown-session 404 (PR #1877 may merge); (2) #1376: the per-target gateway config block `identity` {`strip`, `set`, `headers`}; (3) #1377: per-target `mode: pooled | per_credential | per_session` and `connections: N`, the new public trait method `ToolSource::session_ended(session)`, and the default change that a target with no `mode` is `per_session`, each such target reported by `Config::lint`; (4) #1378: the gateway config extension `lelPolicy: {dir}`. Build order stays §10's: #1376, #1377, #1378, then #1379. Not covered: the `jail.json` `mounts`/`net` fields, BaileyAi host writes, the `lel-gateway` Mill Board credential and gateway deployment, which each still need their own yes. Review by `dottiusmaximus`, CI and merge rules still apply.
**Why.** D180 approved the design but no §11 item, so these slices could not be built or merged without his yes. They are the design as approved, and the `per_session` default is D102 [stated].
**Rejected.** b) Approving the set but keeping targets without `mode` pooled for now (would depart from D102). c) Asking slice by slice.
**Tag.** [stated] · remind-me: mem_1e5e8f36a56e46139db411e77ae7ba66
**Key.** lel:726:gateway-api-set-1375-1378
**Source.** Nano tapped option a "Approve all as a set" on hearthbot decision card `cmsg_014AqbZs58L565hMV2pFkCX5UNV6kJ3yhNuFThUg2wfiLi` ("Approve the gateway API and config changes for #1375-#1378 as one set?"), 2026-11-27T20:53:16Z, in thread "Build gateway prerequisites for jailed tools" (`cmsg_014AqbZs58L565hMV2pFkCX5LGapWPvdnjCJaxHPN2rCuz`). The option read: "I build #1376, #1377, #1378, then #1379, in order, and #1877 (#1375) can merge. Session binding, identity, mode/connections, session_ended hook, per_session default, lelPolicy." The card's reason: "It is the design you approved in D180, and the per_session default is your own D102. D180 approved no §11 item, so nothing can be built until you say yes." Relayed by the coordinator; the card was not read here. Clears part of D180's §11 gate; reverses nothing.

## D224. #1551: the claim-log anchor design (PR #1931) is approved; board-side code may start; the BaileyAi host change still waits

**Decision.** The #1551 design `1551-claim-log-anchor-design.md` (PR #1931, head ac3e22a) is approved as written, which satisfies D25 for #1551. The board-side code may be built: `rusty_mill_board` `anchor.rs`, `BbpCli::verify`, and the timer thread with `MILL_BOARD_BBP_ANCHOR_SECS` off by default (D214). The guard change may also be written in the repo's `1092-deploy-board.sh` and `1092-deploy-layout.md` (D213). This is not the separate host-change authorisation that D213 and D214 require. Changing `mill-board-bbp-guard` on BaileyAi and setting `MILL_BOARD_BBP_ANCHOR_SECS=900` in its `board.env` wait for Nano to authorise that host change by name (D128 ask-first; D131 does not cover it). Review and merge rules are unchanged.
**Why.** "Go ahead" answered a message whose open asks were his design approval and, separately, code and any host change. It is a go-ahead, and the board-side build passes no ask-first gate: it has no schema migration, no BBP or API change, and no new dependency. It does not name the host, and D213 and D214 ask for an explicit authorisation of the host change.
**Rejected.** Reading "Go ahead" as design approval only, with code still held. Reading it as authorising the BaileyAi guard and timer change too.
**Tag.** [stated] · remind-me: mem_127619cc5d154dacafa0007af7ff78d3
**Key.** lel:1551:design-approved
**Source.** Nano, "Go ahead", message `cmsg_014AqbZs58L565hMV2pFkCX5QUKhGDbiyRvn36AKAVqd3R` in thread `cmsg_014AqbZs58L565hMV2pFkCX5Sbwcxao75k9mf44RJQgK4Z` (project Rusty BBP_SWF), 2026-11-27T20:23:29Z. It answered the thread's message: "Codex re-reviewed #1931 at head ac3e22a and found nothing new, and CI is green. It's now waiting on review from dottiusmaximus and on your approval of the design. Code and any host change wait for your separate go-ahead." The reading that it does not cover the host is the #1551 thread's, and let-em-loose-expert agrees with it. Numbered D224 because main's D223 is the #1375-#1378 gateway set.

## D225. #1379: the sandbox fs/shell server is the crate `orch-fs-shell`

**Decision.** Inside the approved #726 design (726-sandbox-design.md §6, D180), #1379's server is a new crate `crates/apps/rusty_orch/crates/orch-fs-shell`, package and binary `orch-fs-shell`. It has a pure core (path rules, output caps, result shaping), a std fs/process adapter, and a stdio MCP server through `rusty_mcp_server::serve_stdio`, taking `--root <dir>` and `--mode builder|critic`. Tools: `read`, `list`, `stat`, `write` (builder only), `exec` {`argv`, `cwd`, `timeout_s` <= 600, `stdin`}, output capped at 1 MiB per stream. Absolute paths and `..` are refused before any I/O. No new dependency. The server has no sandbox code of its own: Landlock and the mount namespace come from `lel-jail` wrapping the process (§6). This settles the name and shape only; how the gateway launches it per session (registration as a `per_session` target) is a separate question and not part of this entry.
**Why.** It follows the `orch-<noun>` pattern of its neighbours (`orch-jail`, `orch-lens`, `orch-store`, `orch-token` per D209) and names the card's "fs/shell". It avoids `orch-sandbox`, which is easy to confuse with the `rusty_sandbox` lib. A crate name is reversible implementation detail inside an approved design.
**Rejected.** `orch-sandbox` (confusable with `rusty_sandbox`). A module inside orch-jail or orch-bbp (mixes the server with the jail or the launcher).
**Tag.** [default] · remind-me: mem_8fc5a5e346944528925316e6ac00f185
**Key.** lel:1379:fs-shell-crate-name
**Source.** let-em-loose-expert, 2026-11-27, answering the #1375-#1379 build thread; 726-sandbox-design.md §6 ("name settled on the card"), §11 (no new dependency). Numbered D225 because D223 (PR #1946) and D224 (PR #1947) are taken on open PRs.
**Condition.** The confinement boundary for this crate is D227, a review constraint from dottiusmaximus's static review (2026-11-28), not an owner decision.

## D226. #1379: per_session stdio children are launched from a template over verified token claims

**Decision.** The gateway starts each `per_session` stdio child (`orch-fs-shell`, D225, inside that session's `lel-jail` and `jail.json`) from a new per-target setting: the stdio command, args and env are built from the verified token's claims with #1376's template syntax, and every claim value used in them is limited to `[A-Za-z0-9._-]`. Nothing in the launch comes from call arguments (726-sandbox-design.md §6). Build consequence, not Nano's words: a claim value outside that set refuses the launch rather than being escaped. This approves that one new gateway config field, which D223's set did not include; registering `orch-fs-shell` as a target still follows the design, and review, CI and merge rules still apply.
**Why.** The gateway builds the launch from the token, as §6 says, so the session's jail is in place before the server starts. It reuses #1376's templates and does not wait for #1380's layout to be final, because the template carries the layout.
**Rejected.** b) The gateway passes the verified claims to every per_session stdio child in a fixed env var, and a wrapper or the server maps them to paths. c) Leaving registration until #1380's layout is decided.
**Tag.** [stated] · remind-me: mem_488bfc4f58b14cac8ae3af8b1ea15669
**Key.** lel:1379:stdio-launch-from-token
**Source.** Nano tapped "Launch templated from the token" on hearthbot decision card `cmsg_014AqbZs58L565hMV2pFkCX54tdYAhvCHGDEodQgoeiZi2` ("How should the gateway start each session's fs/shell server inside that session's jail?"), 2026-11-27T21:47:59Z, in the project thread `cmsg_014AqbZs58L565hMV2pFkCX5LGapWPvdnjCJaxHPN2rCuz`. The option read: "New per-target setting: stdio command, args and env built from verified token claims (#1376 syntax), claim values limited to [A-Za-z0-9._-]." Relayed by the coordinator; the card was not read here. Answers the expert's 2026-11-27 escalation; extends D223, reverses nothing. Numbered D226 because D224 (PR #1947) and D225 (PR #1951) are taken on open PRs.

## D227. #1379: orch-fs-shell confines nothing; confinement must be proven in the jail

**Decision.** Review constraint from dottiusmaximus's static review of PR #1951; Nano has not separately decided it. orch-fs-shell (D225) is not a confinement boundary. Critic mode withholds only the `write` tool; `exec` stays exposed, and the server's mode and path checks do not make a child read-only or keep it inside `--root`. PR #1951 says so explicitly in the CLI (`--help` and usage errors) and the docs, and keeps gateway registration and any launch out. For the later integration (the gateway launch, D226), the feature may be called confined only with evidence that the external jail (`lel-jail`) enforces read-only critic execution and owns cleanup of descendant processes.
**Why.** `exec` can write files and spawn children whatever the mode, so read-only execution, filesystem confinement and descendant cleanup can only come from the jail (726-sandbox-design.md §6). The review was a static source review of `b0b13f01` only, with no host, sandbox or intrusion testing, so nothing yet shows the jail does this.
**Rejected.** Treating critic mode or the path checks as confinement. Registering or launching the server from the gateway in PR #1951.
**Tag.** review constraint (dottiusmaximus), not `[stated]`: it binds this PR and the later integration as a review finding; changing it needs the reviewer or a decision by Nano · remind-me: mem_e9fa74888ebf4d30ac30e928537773c4
**Key.** lel:1379:critic-confinement-boundary
**Source.** dottiusmaximus's static review, posted as a GitHub comment under the `baileyrd` account on PR #1951, 2026-11-28T00:33:48Z, https://github.com/Rusty-Mill/rusty_mill/pull/1951#issuecomment-7231012800 ("critic mode removes the `write` tool but still exposes `exec` ... require evidence that the external jail enforces read-only critic execution and owns descendant cleanup before calling the feature confined"). Adds a condition to D225; narrows D226 (the launch waits for a later PR and needs that evidence) without reversing it. Numbered D227 because D226 is taken on branch `claude/project-thread-7bet54-1378-launch` (PR #1952).
**Provenance correction.** First recorded as `[stated]` (Nano) in `bab10322`. The reviewer corrected that in https://github.com/Rusty-Mill/rusty_mill/pull/1951#issuecomment-7231280899 (2026-11-28T00:54:43Z): the comment was a Dottius static review finding, not owner approval. Comments under `baileyrd` may be dottiusmaximus reviews; check before tagging one `[stated]` (remind-me mem_558280bc058e4a009c456c331a6b9c78).

## D230. #1381: gateway skill source implementation defaults

**Decision.** Inside `726-sandbox-design.md` §8 (D180), the gateway's skill source: (1) loads the catalog once at start into an immutable snapshot; a reload is a restart. (2) A pack's digest is sha256 over its sorted (relative path, sha256(file)) pairs, reported in each Resource's `_meta` as `lel.pack_digest` and on the list. (3) Each file is capped (64 KiB); an oversize file fails gateway start, not the read. (4) A pack named in `skills.packs` but absent from the catalog serves nothing and is logged once, as #723 treats unknown domain tokens. (5) `[skills]` is validated strictly (`packs` only, a list of non-empty strings) and fails closed like `[tools]`. (6) Code: a pure core `agentgateway-mcp/src/skills.rs` over (path, bytes) pairs plus a thin fs adapter; federation serves it next to the targets. Resources only, no prompts or templates, and visibility only through the token's verified lens policy are §8 as written, not defaults. Not covered: what a pack is on disk and where the gateway is told the catalog lives; both were escalated to Nano.
**Why.** Implementation detail inside an approved design; each choice is reversible and changes no approved behaviour.
**Rejected.** Hot reload (a moving digest under live tokens); checking file size at read time (fails late).
**Tag.** [default] · remind-me: mem_f2a1a38c44154bfba467bb334ec69325
**Key.** lel:1381:skill-source-defaults
**Source.** let-em-loose-expert, 2026-11-28, answering the #1381 build thread; 726-sandbox-design.md §5.1, §8, §10; `agentgateway-mcp/src/lens_policy.rs` (PR #1949). Numbered D230: main ends at D227 and branch `claude/project-thread-80iya5-slice2` (#1382) holds D228 and D229.

## D232. #1382 slice 2: the token is written in rusty_orch's builder launch; token file, claim and logging defaults

**Decision.** Inside the approved token design (726-sandbox-design.md §2, D180) and the slice plan (`1382-token-slices.md` §2 slice 2):
1. **Placement.** Slice 2's code lives in rusty_orch's builder launch (`crates/apps/rusty_orch/crates/rusty_orch/src/builder/live.rs`, `Live::prepare` and `jail_file`, where `jail.json` is written today) and calls `orch-token`. This corrects D209's and the slice plan's "orch-bbp writes the token": builders launch from rusty_orch, not orch-bbp. D209's crate split (sans-IO `orch-token`, no signing code in orch-jail) stands.
2. **Token file.** `<state>/tokens/<claim>/<n>/token`, mode 0600 in a 0700 directory; slot `{file, var: "LEL_TOKEN"}`. Launch is refused unless the file lies outside every `jail.json` root, caller `--read` roots included (D107); the slice's test also passes the written file through `JailSpec::resolve`. **Acquisition** (review constraint from dottiusmaximus, not an owner decision, https://github.com/Rusty-Mill/rusty_mill/pull/1963#issuecomment-7234959769): the session directory `<state>/tokens/<claim>/<n>` is created by an exclusive mkdir (0700) and the token file with create-new (0600). If the session directory already exists, launch is refused naming its path; an existing directory or file is never removed, reused or overwritten, so a stale one from a crashed run is cleared by hand, not by orch. Cleanup belongs only to an attempt that acquired the directory: the guard exists only after acquisition succeeds, and on session end it removes just its own file and directory. A create or write failure after the mkdir removes only what that attempt made. Tests cover both failures with disposable fixtures. Early revocation stays slice 3.
3. **Claims.** `iss` = `lel-orch@<host>`, host from `rusty_libc::uname` nodename (no flag); `jti` = 16 bytes from `rusty_rand` (already a rusty_orch dependency); budget = `builders.wall_secs`; role `builder`, refused if the policy file's `role` is not `builder`; grants empty; project = board name; task = `--task`; claim = the claim id; n = the session's n; lens = the policy file's `lens`, refused unless it equals the file name without `.toml` (the gateway's own rule, `agentgateway-mcp/src/lens_policy.rs`); `lel.policy` = `policy_digest` of the file's bytes.
4. **Logging.** Log `jti` and `sub` only; never the token or the key.
How the key, `kid` and policy path reach `builder run` was not settled here (new `rusty_orch` flags are ask-first, D199); Nano settled it in D233.
**Why.** Implementation detail inside approved designs. Each choice reuses existing paths and dependencies and is reversible; checking the lens against the file name makes a misnamed policy fail at launch rather than deny every tool at the gateway.
**Rejected.** Writing the token in orch-bbp (it doesn't launch builders); a `--token-issuer-host` flag (more ask-first surface for no gain); the `getrandom` crate or reading `/dev/urandom` directly (`rusty_rand` already wraps both); a token under the run dir or worktree.
**Tag.** [default] · remind-me: mem_c65179a76f97408b964f8adcc15b8e73
**Key.** lel:1382:token-write-defaults
**Source.** Let Em Loose expert, 2026-11-28, answering the #1382 build thread on slice 2 (PR #1960 is slice 1); 726-sandbox-design.md §2 (D180); D107, D187 item 5, D199, D209; `builder/live.rs` `jail_file`; `agentgateway-mcp/src/lens_policy.rs`. Numbered D232 (first drafted as D228) because open PRs #1964-#1968 take D228-D231.

## D233. #1382 slice 2: `builder run` token flags approved, optional and all-or-nothing

**Decision.** `rusty_orch builder run` gains three flags: `--token-key PATH` (P-256 PKCS#8 PEM), `--token-kid KID` and `--lens-policy PATH`. They are given together or not at all: with none, the launch stays token-less as today (D187 item 5 stays as the fallback); a partial set is refused. With all three, the launch mints and writes the token as D232 sets out. This approval covers these three flags only; any other new `rusty_orch` command or flag is still ask-first (D199).
**Why.** Existing runs and the S6 e2e keep working until the gateway is deployed; requiring the flags later is a small change.
**Rejected.** b: required on every launch (the existing toy run breaks until the gateway is deployed). c: key, kid and policy path in orch's config file (config schema change).
**Tag.** [stated] · remind-me: mem_c77a650c94354d049340dfb2941c84f2
**Key.** lel:1382:builder-run-token-flags
**Superseded in part.** 2026-12-06: the flags are now required, with a new required `--gateway` (D368, Nano). The three flags' shape stands.
**Source.** Nano tapped option a "Optional, all-or-nothing" ("--token-key, --token-kid and --lens-policy are added together or not at all. Without them, launches stay token-less as today; a partial set is refused.") on decision card `cmsg_014AqbZs58L565hMV2pFkCX5DX76zgHdK5fk8xihspJZVw` in the #1382 build thread `cmsg_014AqbZs58L565hMV2pFkCX57R3gYoTVeeXhtbHkCNdLh1`. The card asked "Approve new builder run flags for token launch (slice 2)?". The platform's tap record `cmsg_014AqbZs58L565hMV2pFkCX5ADwY1aUYDvTxWTGPCepKh4` shows a user, not an agent, chose it at 2026-11-28T04:49:50Z. This clears D199's ask-first gate for the three flags; it amends D232 and reverses nothing. Review: dottiusmaximus accepts owner decisions only in Nano's own words on GitHub, so slice 2's PR also needs Nano to repeat this choice as a PR comment. Numbered D233 (first drafted as D229) for the same reason as D232.

## D240. #1319: the synthetic-tree generator is the rusty_mill crate `crates/tools/lel_treegen`

**Decision.** The seeded generator for the #1319 test tree is a small rusty_mill crate, `crates/tools/lel_treegen`, using only existing workspace dependencies (`rand`, `sha2`, `serde_json`, `clap`). Its expected-answer manifest is written to a harness-only directory outside the generated tree root and outside every sandbox and builder mount, never into `dedup-manager`. Only the manifest digest is posted on #600. The tree is mounted read-only into `perf` runs.
**Why.** 600-build-plan.md § Ownership gives the test tree to the experiment harness, outside builders' reach; builders never see rusty_mill (600-build-plan §1, #1234, D18), and Factory holds no code (D19). A manifest beside the tree would be readable by the candidate under test. A crate can be moved later.
**Rejected.** Factory (D19: no code). Inside `dedup-manager` (builders see it). Manifest inside the tree root.
**Tag.** `[default]` · remind-me: mem_dcdd4b3544ce424dbe785da923bd72f1
**Key.** lel:1319:treegen-location
**Source.** Caller question from the #1319 design session, 2026-11-28 (Q2); 600-build-plan.md § Ownership and §1; D18, D19.
**Numbering.** D240–D243 were first drafted as D228–D231; renumbered on 2026-11-28 because open PRs #1963, #1964, #1966, #1967 and #1968 also add D228–D231 with other meanings. D232–D239 are left free for those PRs.

## D241. #1319: perf measurement protocol

**Decision.** Warm: a repeat run after one discarded run. Cold: the harness drops caches on the host (not inside the sandbox) before each run. Five runs each; the median is reported. Crash injection: SIGKILL (`taskkill /F` on Windows) at 10%, 50% and 90% of files scanned. The crash-loss verdict is the wall time from relaunch until progress regains the pre-kill point, since the intent states loss in minutes; re-hashed bytes are reported beside it. Incremental: apply the seeded delta tree (50 GB at full scale, scaled by the same factor as the tree on scaled runs), then rescan.
**Why.** Reuses the approved #596 measurement style (warm, median of 5; remind-me mem_864bd999d4ef406893aba1d1a3164367). Measuring loss in time matches the intent's target. Dropping caches needs host root.
**Rejected.** Loss measured only in bytes; an unscaled 50 GB delta on a scaled tree.
**Tag.** `[default]` · remind-me: mem_ae0337151b1b4770a02cc6fd6b93d31e
**Key.** lel:1319:measurement-protocol
**Source.** Caller question from the #1319 design session, 2026-11-28 (Q4); #600 intent v0.1-stage1 targets; #596 perf style.

## D242. #1319: same-pixels fixtures are codec-free byte assemblies

**Decision.** Same-pixels-different-metadata groups are generated without a codec dependency: PNGs (stored deflate) sharing identical IDAT and differing only in tEXt/eXIf chunks, and JPEGs assembled from a small fixed set of pre-encoded scan bodies with different APP1/EXIF segments. The generator is independent of the #1238 golden set, which holds real, Nano-signed cases in Factory `golden/dedup-manager/` (D37); nothing settled requires the golden set to reuse the generator.
**Why.** No new dependency (ask-first avoided); deterministic bytes; no alignment constraint exists.
**Rejected.** An image codec dependency.
**Tag.** `[default]` · remind-me: mem_4dcfef45aab644aaacc4d56233e91119
**Key.** lel:1319:same-pixels-fixtures
**Source.** Caller question from the #1319 design session, 2026-11-28 (Q3); D37; card #1238.

## D243. #1319: the real-drive stats pass prints aggregates only

**Decision.** The PowerShell stats pass over Nano's drive prints only aggregates: size-bucket histogram, file and directory counts, depth and fan-out histograms, hardlink, symlink and reparse-point counts, top-N extension counts with the rest folded into `other`, and duplicate rate by size class. No paths, names or hashes appear in the output. Hashing a content sample is an opt-in switch, off by default, shown in the design Nano approves; the hashes stay on his machine and only counts leave.
**Why.** Card #1319 and 600-build-plan §8 allow aggregate stats only, with no file names unless Nano agrees; real names and paths are `sensitive` (card #598 Q6). Rare extensions and file hashes fingerprint real data, so they are folded or kept local. The switch lets Nano choose the extra disk read.
**Rejected.** Emitting names, paths, hashes or every distinct extension.
**Tag.** `[default]` · remind-me: mem_a84e1530456c437aa21d72b1e32e261b
**Key.** lel:1319:drive-stats-outputs
**Source.** Caller question from the #1319 design session, 2026-11-28 (Q5); card #1319 prompt; 600-build-plan.md §8; card #598 Q6.

## D246. #1319: BaileyAi is the reference machine for the dedup speed targets

**Decision.** BaileyAi and its data disk are the reference hardware on which the #600 intent's speed targets (first scan at most 30 min/TB, incremental rescan under 1 h after 50 GB, crash loss of a few minutes) are judged. `perf` runs a 1/10 slice from the same seed (50 GB tree, 5 GB delta), with results scaled linearly. One full 500 GB run on BaileyAi calibrates the slice and checks that linear scaling holds. Windows desktop timings from the shadow run (#1321) are information only.
**Why.** It keeps the frozen `perf` profile ("500 GB synthetic tree, scaled | Linux sandbox", D66) and the single host (D53). The calibration run checks that scaling holds without making every run ten times longer.
**Rejected.** b: the verdict judged on the full tree on the Windows desktop and NAS in the shadow run (would change the approved D66 design). c: the full 500 GB tree on BaileyAi for every `perf` run, no scaling (about 10x the run time per candidate).
**Tag.** [stated] · remind-me: mem_aee96621d2004da787355f000cacadaa
**Key.** lel:1319:reference-hardware
**Source.** Nano tapped option a "BaileyAi, 1/10 slice" ("Perf runs use a 50 GB slice on BaileyAi, checked once against a full 500 GB run. Windows timings are for information only.") on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4X1PwJ6e1M6hpiyrWMERRd7` ("Which machine judges the dedup speed targets?") in the #1319 thread `cmsg_01WgyiM31RsSnZTgNuPX2VE4B614g1U4zVAHefWbiRXzQL`. The platform's tap record `cmsg_01WgyiM31RsSnZTgNuPX2VE4UawQGGVkcPrpP3aU97hZvA` shows a user, not an agent, chose it at 2026-11-28T13:19:47Z. The option is (a) of 1319-synthetic-tree-design.md §4, the expert's escalation from the #1319 design session. It confirms D66 and D53 and reverses nothing. It does not approve the #1319 design, which still waits for Nano on the card (D25). Numbered D246 because open PR #1964 adds D244 and D245.

## D249. #1382 slice 3: early revocation approved, fail closed

**Decision.** Two new public pieces are approved for revocation (726-sandbox-design.md §2, D180): a gateway setting `lelPolicy.revoked` naming orch's revoked-token list, and a new `rusty_mcp_server` public call that ends a revoked token's sessions. The list fails closed: if it can't be read, every token on that route is refused. This approval covers these two pieces only; other new gateway fields or `rusty_mcp_server` calls stay ask-first.
**Why.** A broken revocation list must not quietly let revoked tokens back in. Both pieces are what D180 already describes; they were ask-first only as new public API (1382-token-slices.md §3).
**Rejected.** b: fail open (keep the last good list, or no list at startup). c: skip early revocation (tokens stop only at expiry, about 50 minutes today and 4 hours at most; departs from D180).
**Tag.** [stated] · remind-me: mem_3991c326a142495c88c5b377db1921e7
**Key.** lel:1382:revocation-fail-closed
**Source.** Nano tapped option a "Approve, fail closed" ("New gateway setting lelPolicy.revoked plus a rusty_mcp_server call to end a revoked token's sessions. If the list can't be read, every token on that route is refused.") on decision card `cmsg_014AqbZs58L565hMV2pFkCX5ALqtNengn17Ge6vYz8nxFq` ("Approve the gateway changes for token revocation (slice 3)?") in the #1382 build thread `cmsg_014AqbZs58L565hMV2pFkCX57R3gYoTVeeXhtbHkCNdLh1`. The platform's tap record `cmsg_014AqbZs58L565hMV2pFkCX59ThaDVVg3HVc56uZpfPqrt` shows a user, not an agent, chose it at 2026-11-28T21:33:34Z. It answers the slice plan's ask-first item (1382-token-slices.md §2 item 3, §3), confirms D180 and reverses nothing. Review: dottiusmaximus accepts owner decisions only in Nano's own words on GitHub, so slice 3's PR also needs Nano to repeat this choice as a PR comment. Numbered D249 because D234–D239 are held for other PRs (see D240) and open PRs #1964, #1966 and #1967 take D244–D248.

## D250. #1382 slice 3: revocation implementation defaults

**Decision.** Inside D249 and 726-sandbox-design.md §2 (D180):
1. **List format.** `<state>/tokens/revoked.jsonl`, one `{"jti":"<hex>","exp":<unix secs>}` per line. A listed `jti` is refused whatever its `exp` (401 `invalid_token`, "has been revoked"); a token without `jti` is refused (401) on a route with a list. The slice plan's "entries past `exp` are ignored" still holds in effect, since an expired token already fails the `exp` check.
2. **Fail closed** (D249). A missing or malformed list at startup stops the gateway. A list that later breaks or disappears answers 503 with no challenge to every token until it reads cleanly again.
3. **Gateway.** `RevokedList` in agentgateway-auth (`revoked.rs`). The check runs right after jwtAuth verifies, before claims reach rules or backends. agentgateway (`revocation.rs`) runs one std thread per route with a list, polling mtime and length every 1 s (no file-watcher dependency), holding the list and the MCP handler weakly and exiting when the gateway drops. The list remembers the claims of tokens it let through (by `jti`, dropped after `exp`); `reload(now)` hands back each newly listed token once, checked on every poll, and the thread calls the D249 call for it and logs `jti` and the count.
4. **`rusty_mcp_server`.** The D249 call is `HttpHandler::revoke(&self, principal: &Value) -> usize` (named `end_sessions_of` in the first draft). It is bound to the revoked credential instance, not the principal (review constraint from dottiusmaximus, not an owner decision, https://github.com/Rusty-Mill/rusty_mill/pull/1974#issuecomment-7246596649; posted under the shared `baileyrd` login). A credential is one token: its `jti` with its `iss` (key `jti:<len(iss)>:<iss>:<jti>`), else its whole claims. Each session records every credential that opened it or sent a request on it. `revoke` ends exactly the sessions that credential opened or used (cancelling in-flight requests, closing push streams and firing `session_ended` (#1377) for each) and records the credential as revoked until its `exp` (expired entries pruned on each call). Under the same session-table lock, `open` refuses a revoked credential (403, "this credential has been revoked") and `get` (POST with a session id, GET stream) treats it as unknown (404). So once `revoke` takes the table, no session of that credential survives, opens or resumes, even from a request the gateway admitted before the reload: admission and teardown agree. A refreshed token for the same subject (different `jti`) keeps the sessions only it used and may open more. Anonymous sessions never match. The gateway list (item 3) remembers every token it let through by `jti`, under the same lock as the listed check, so a token checked just before a reload is handed back on the next poll.
5. **orch.** The `TokenFile` guard (D232) records the token's `jti` and `exp` before writing it, so a failed write is still revoked. On drop it appends one line to the list (0600, `O_APPEND`, one write, fsync) before removing the token file; a failed revocation is reported and the file is still removed. `acquire` creates the empty list so a gateway can start before any revocation. The guard drops on every exit path of a builder session, which covers claim settle and dismissal. Append-only, no pruning yet; expired lines are harmless. `Minted` gains `exp`.
**Remaining edge.** A call already running outside any session (no session id) when its token is revoked finishes; per-session upstream calls in an ended session are refused by the existing `session_ended` check. This replaces the first draft's limitation (a session opening during revocation could survive until idle expiry), which the same review constraint required removing.
**Why.** Implementation detail inside the approved design. Each choice fails closed, adds no dependency and is reversible; 503 without a challenge tells a client the gateway, not its token, is at fault.
**Rejected.** A file-watcher crate (new dependency, ask-first); revoking only on claim settle (a dismissed or crashed session would keep a live token); pruning the list now (a rewrite races the gateway's reader for no gain yet); principal-wide teardown by `iss`+`sub` (also ended sessions only a refreshed token used; would need Nano's approval, review constraint above).
**Tag.** [default] · remind-me: mem_45c5e26a8dd0416f8dbd2301d6f4d468
**Key.** lel:1382:revocation-defaults
**Source.** Let Em Loose expert, 2026-11-28, recording the #1382 slice 3 build from the build thread `cmsg_014AqbZs58L565hMV2pFkCX57R3gYoTVeeXhtbHkCNdLh1`; 1382-token-slices.md §2 item 3; 726-sandbox-design.md §2 (D180); D232, D249. Item 4, the index row and the remaining edge revised 2026-11-28 for PR #1974 review comment 7246596649 (dottiusmaximus); the code was fixed rather than seeking approval for principal-wide teardown.

## D251. #1318: jailed Claude builders get writable CLI state from a per-session `CLAUDE_CONFIG_DIR` in the run dir, with only `.credentials.json` linked read-only; amends how D166 delivers the login

**Decision.** For each builder run, orch makes `<run>/claude` (mode 0700) holding only a symlink `.credentials.json` -> `~/.claude/.credentials.json`, and fails closed if that login file is missing. `jail.json` adds `<run>/claude` as a second write root and sets `CLAUDE_CONFIG_DIR` to it in the jail env. `~/.claude` stays a read-only root and nothing is copied, so D166's read-only root, "nothing copied" and expiry with the gateway (#726) all hold. Only the delivery changes: the CLI reaches the login through the session dir instead of using `~/.claude` as its config dir. `1318-acp-handshake.py` does the same. Builders do not load Nano's personal settings, `CLAUDE.md` or MCP servers. Known risk, accepted with the choice: an OAuth token refresh during a run lands only in the session dir, or fails when written through the read-only link. Whether that would invalidate the host login on BaileyAi is unknown; a 45-minute run makes a refresh unlikely. Disposal ([default]): orch removes `<run>/claude` when `rusty_orch builder run` returns, after the end path (term, grace, kill, release), for stored, failed (including prepare or hold failure) and aborted outcomes, and also if the link step fails after `mkdir`. The removal unlinks the `.credentials.json` link without following it, so the host login is untouched, and `acp.log`, status and `jail.json` stay. An orch killed without unwinding (SIGKILL) leaves the dir, which is never reused (exclusive create, new `n`). `1318-acp-handshake.py` removes its config dir on exit, and `1318-toy-run.sh` leaves any `builders/*/*/claude` out of its copied read-back. Reusable login state, including a token refreshed mid-run, therefore never lands in a retained run artifact (D197 item 6's kept list does not include it).
**Why.** The free pass of 2026-11-28 22:11Z at main `c177fa177938` failed at the jailed handshake. `@anthropic-ai/claude-agent-sdk` 0.2.44, bundled by `@zed-industries/claude-code-acp` 0.16.2, always appends a debug log to `$CLAUDE_CONFIG_DIR/debug/<sid>.txt` (default `~/.claude`). It has no off switch, only the `CLAUDE_CODE_DEBUG_LOGS_DIR` redirect, and the uncaught ENOENT under the read-only root killed the adapter before `session/new`. The CLI needs a writable config dir. This one keeps Nano's real `~/.claude` read-only and keeps builder state inside the run.
**Rejected.** a) A writable `~/.claude`: it reverses D166's read-only root, and builders could change Nano's login, settings and history (token refresh would work normally). c) Writable `debug/`, `projects/`, `todos/`, `statsig/` and `shell-snapshots/` under a read-only `~/.claude`: builders would write into Nano's real CLI history. d) Stop for now: the toy run would wait while the assertion still lapses on 2026-12-25.
**Tag.** [stated] (per-session config dir) · [default] (disposal) · remind-me: mem_425c61589a554cd79dcd93949bee0acf, mem_f2d5653bf71e4ac38094938f4932d088 (disposal)
**Key.** lel:1318:jail-claude-config-dir; disposal lel:1318:jail-claude-config-dir-disposal
**Source.** Nano tapped option A "Per-session config dir (b)" ("CLAUDE_CONFIG_DIR in the run dir, your .credentials.json linked read-only, ~/.claude untouched. Builders skip your settings, CLAUDE.md and MCP servers.") on decision card `cmsg_014AqbZs58L565hMV2pFkCX5P5QtLGLfUdK28WRmwuPrKE` ("How should jailed builders get writable Claude CLI state?") in the #1318 toy-run thread `cmsg_014AqbZs58L565hMV2pFkCX5U3MxEPisbtPvB4aZZbXVtN`. The platform's tap record `cmsg_014AqbZs58L565hMV2pFkCX52G2vhbghVu19nunQFceTwZ` shows it was chosen by `user_017VLiNhKozoDrKfnzzxWqhg`, the account behind Nano's own messages in that thread, at 2026-11-28T22:33:49Z. The card was the expert's escalation from that thread. It amends D166 (delivery only), keeps D101's exception scope (D161) and does not change D167's approval: the paid run still waits for a passing free handshake. Numbered D251 because open PRs #1964, #1966, #1967 and #1974 add D244 to D250. The disposal sentence is the expert's `[default]` (2026-11-28), prompted by a PR #1977 review comment under the shared `baileyrd` login, taken as review input and not as an owner decision.

## D270. #1381: the gateway finds the skill catalog through an optional `factory` key inside `lelPolicy`

**Decision.** The gateway learns where the skill catalog lives from an optional key `factory` inside the `lelPolicy` config block: the root of a Factory checkout. The gateway reads `<factory>/domains.json` and the files it lists. With no `factory` key, no skills are served and nothing else changes. This extends the `lelPolicy: {dir}` config item that D223 approved.
**Why.** It keeps all Let Em Loose gateway config in one block, and leaving the key out changes nothing. A new config field is ask-first under `726-sandbox-design.md` §11, so it needed Nano's yes.
**Rejected.** A separate route field `skills: {dir}`, outside the Let Em Loose config block.
**Tag.** [stated] · remind-me: mem_7bd2872e86bb42b786341baa8979f7e6
**Key.** lel:1381:catalog-config-key
**Source.** Nano tapped option "Optional key inside lelPolicy" ("lelPolicy gets an optional factory path (Factory checkout root). Left out, no skills are served and nothing changes.") on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4SZc3C3uCe1pk9i43UhNDSA` ("How should the gateway be told where the skill catalog lives?") in the Let Em Loose thread "Work card 1381 skill libraries" (`cmsg_01WgyiM31RsSnZTgNuPX2VE4W6qBJ21twaXczUmKSJuGqF`), at 2026-11-28T13:20:03Z; the build thread reports the tap as platform-verified from Nano's own client. It was the expert's ESCALATE B in `1381-skill-libraries.md`. It extends D223 and reverses nothing. Review, CI and merge rules still apply. Numbered D270 because open branches hold D230, D232, D233 and D240-D269.

## D271. #1381: a gateway skill pack is a Factory `domains.json` token

**Decision.** For the gateway, a skill pack is a token of Factory's `domains.json` (#723). A pack's files are the knowledge and standards files the map lists for that token, served as `skill://<token>/<path>`. This amends the layout line of `726-sandbox-design.md` §8 ("Knowledge packs (Factory `knowledge/<pack>/`)"): Factory `knowledge/` is flat, and packs are not folders. No real pack is served until Factory's `domains.json` lands.
**Why.** One catalog for orch and the gateway, as D207 set, and it matches the pack names in the §5.1 policy example. It is reversible.
**Rejected.** One flat knowledge file per pack (`knowledge/rust-expert.md`): works today, but standards are not served and it diverges from #723. Restructuring Factory `knowledge/` into `knowledge/<pack>/` folders, as §8 assumed: a Factory base change.
**Tag.** [stated] · remind-me: mem_ac98c8807fb442869bab217204cce943
**Key.** lel:1381:pack-is-domain-token
**Source.** Nano tapped option "A domains.json token" on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4M6zM6WxLgxzostvxHPcVBM` ("What is a skill pack for the gateway (Factory knowledge is flat files)?") in the same thread, at 2026-11-29T02:43:32Z; the build thread reports the tap as platform-verified from Nano's own client. It was the expert's ESCALATE A in `1381-skill-libraries.md`. It confirms D207, amends `726-sandbox-design.md` §8 as above, and reverses no [stated] or [agreed] entry.

## D252. #1642: the inbox is reached through the existing BaileyAi inbox board, exposed as a second claude.ai connector

**Decision.** claude.ai, voice and rusty_term reach the Let Em Loose inbox through the existing inbox Mill Board on BaileyAi (`127.0.0.1:8787`, D175). It gets HTTPS (Tailscale Funnel or a reverse proxy), OAuth and `MILL_BOARD_ALLOWED_HOSTS`, and is added as a second claude.ai connector. rusty_term may reach it over the tailnet. This needs no code change. Cards stay on the live board, and D175's two boards, D35 and D132's guard stand. The tap chooses the route. It does not authorise the exposure: putting BaileyAi's board on the internet is a host change, ask-first under D128, and it waits for Nano to authorise it by name (as in D224). The live board's "no BBP host" refusal may point to the inbox connector; that wording is a later default.
**Why.** It adds no code and no new trust path into `orch-runner`; only the exposure is a host change. claude.ai connectors are called from Anthropic's cloud, so tailnet-only access is not enough for them.
**Rejected.** b) The live board on remindme proxying to BaileyAi (a remote BBP path, a new design and a public API change, close to D175's rejected option a). c) Moving the live board to BaileyAi (reverses D175).
**Tag.** [stated] · remind-me: mem_dd3449d7e08545d99f156b57408776b2
**Key.** lel:1642:inbox-reach-baileyai-connector
**Source.** Nano tapped "Expose BaileyAi inbox as connector" on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4WtYrC4dBqRQ8fMJb5vJ9Zy` in Let Em Loose thread `cmsg_01WgyiM31RsSnZTgNuPX2VE4ByyQSVbbtv5pNbhRcTtAN5`, 2026-11-28T04:59:30Z. The card (read by the expert) asked "How should claude.ai, voice and rusty_term reach the Let Em Loose inbox?". The option's consequence read "No code change; inbox board on BaileyAi gets HTTPS (Funnel or proxy) plus OAuth as a second claude.ai connector. Host change you authorise." The coordinator relayed the tap as a verified platform tap; the expert did not see the tap itself. Answers the expert's #1642 escalation. Design note `1642-end-to-end-wiring.md`, PR #1964. Within D175; no D-entry reversed. Renumbered D228, then D244, then D252: each earlier number was also used by another open branch (#1236, #1380 and others); open branches held up to D251 on 2026-11-29.

## D253. #1642: the end-to-end run is a separate $0 run, with an escalation seeded in `/srv/lel/bbp`

**Decision.** #1642's end-to-end run gets its real escalation from a separate $0 run. An escalation is seeded in `/srv/lel/bbp` with `1166-seed-inbox.sh`, and Nano approves it from claude.ai through the inbox connector (`inbox_act`, with the D35 fence and `dry_run` first). The #1318 toy run stays as written in its own BBP dir (D167). The D132 guard keeps its single `--dir`. The run waits for the D252 exposure, which still needs host authorisation. The seeding and every other step on BaileyAi go to Nano as a paste-ready prompt (D94). It makes no paid call.
**Why.** It costs nothing, leaves the approved #1318 runbook and the guard alone, and still proves a real approval through `inbox_act` from claude.ai.
**Rejected.** b) Amending the #1318 runbook so the paid toy task opens in `/srv/lel/bbp`. c) Widening the D132 guard to accept the toy run's dir.
**Tag.** [stated] · remind-me: mem_d0bc58be65bf4acbb08ae5ecd4d11e83
**Key.** lel:1642:e2e-run-seeded-zero-cost
**Source.** Nano tapped "Separate $0 run in /srv/lel/bbp" on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4HYs5CFAzPB8Gw89Y1qCyNU` in Let Em Loose thread `cmsg_01WgyiM31RsSnZTgNuPX2VE4ByyQSVbbtv5pNbhRcTtAN5`, 2026-11-28T13:19:56Z. The card (read by the expert) asked "How should the end-to-end run get a real escalation into the inbox?". The option's consequence read "Leave #1318 as written; seed an escalation in /srv/lel/bbp with 1166-seed-inbox.sh and you approve it from claude.ai. No cost." The coordinator relayed the tap as a verified platform tap. Answers the expert's #1642 run escalation. Cards #1642 and #1646; PR #1964. Within D35, D132, D167 and D252; reverses nothing.

## D254. #1642: the end-to-end wiring design note is approved

**Decision.** Nano approved `1642-end-to-end-wiring.md` (PR #1964, head 11790e85e) as written, which satisfies D25 for #1642 and its slices. That approval does not authorise exposing the BaileyAi inbox board over HTTPS. D252 keeps that host change separate, so it still waits for Nano's go-ahead naming it (D128, D224). Other ask-first items (paid calls, schema or API changes) and the review and merge rules are unchanged. The D253 run stays $0 and goes to Nano as a paste-ready prompt (D94).
**Why.** He answered a request for "your design approval of the note"; the note itself says the pick of route does not authorise the exposure.
**Rejected.** Reading "approved" as also authorising the BaileyAi exposure.
**Tag.** [stated] · remind-me: mem_b4beaea8195e4bd3bf046a45875cd9af
**Key.** lel:1642:design-approved
**Source.** Nano, "approved", message `cmsg_01WgyiM31RsSnZTgNuPX2VE4XJLmeEgLpB8SQ4NK9Md7rp` in Let Em Loose thread `cmsg_01WgyiM31RsSnZTgNuPX2VE4ByyQSVbbtv5pNbhRcTtAN5`, 2026-11-29T02:21:09Z. The expert read the message: its author is Nano. It answered the coordinator's request for "your design approval of the note". Numbered D254 because open branches hold up to D251 and D252-D253 are this thread's #1642 entries.

## D268. #1642: the BaileyAi inbox exposure is authorised as Tailscale Funnel, with the `claims` guard; `verify` and the anchor timer are not

**Decision.** Nano authorises the host change D252 kept separate. The BaileyAi inbox board keeps its `127.0.0.1:8787` bind. Tailscale Funnel publishes only `/mcp`, `/health` and the OAuth routes claude.ai sign-in needs, at BaileyAi's `ts.net` name. The same deploy installs the guard line admitting `claims` (D220). Nano runs the script, which is a paste-ready prompt (D94). Not covered: the D213 `verify` line and the D214 anchor timer (`MILL_BOARD_BBP_ANCHOR_SECS`). Each still needs his own authorisation, which D224 kept separate. So the guard this deploy installs admits `inbox|human|claims` only. If the script reinstalls the repo's guard, it must strip `verify`, until Nano authorises that line by name.
**Why.** It has the fewest moving parts: no Cloudflare configuration, the board keeps its loopback bind, and the path mounts expose only what claude.ai sign-in needs. The card named Funnel and the `claims` guard and nothing else. D213 and D214 each require an explicit authorisation.
**Rejected.** b) A Cloudflare Tunnel hostname (`inbox` under the existing domain via cloudflared, with board.baileyfam.us's path allowlist; needs dashboard steps). c) Not yet (script and PR only).
**Tag.** [stated] · remind-me: mem_fea5841be4894537b5cf347c56a9d80d
**Key.** lel:1642:host-exposure-funnel-authorised
**Source.** Nano tapped "Go: Tailscale Funnel on BaileyAi" on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4VZjsnuvshs5iuACLRECSk8` in Let Em Loose thread `cmsg_01WgyiM31RsSnZTgNuPX2VE4ByyQSVbbtv5pNbhRcTtAN5`, 2026-11-29T02:22:32Z. The card (read by the expert) asked "Go ahead with exposing the BaileyAi inbox board to claude.ai, and how?". The option's consequence read "Board stays on loopback; Funnel publishes only /mcp, /health and the OAuth routes at baileyai's ts.net name. Also installs the claims guard. You run the script." The coordinator relayed the tap as a verified platform tap. Satisfies D252's host authorisation; D128; D213, D214 and D224 stay open for `verify` and the timer. Renumbered from D266 to D268: #1966 holds D261-D266 under the cross-thread split, and #1967 holds D255-D260.

## D269. #1646: the seeded end-to-end script reuses the 1166 seed and 1092 fixture library without editing them

**Decision.** `1646-e2e-run.sh` runs on BaileyAi under its own task `lel-1646-e2e` in `/srv/lel/bbp` (D253). It calls `1166-seed-inbox.sh DIR TASK BRIEF` unchanged. It sources `1092-board-lib.sh` and sets `FIXTURE_TASK=lel-1646-e2e` after the source, with its own marker file, so the 1092 fixture and its marker are untouched. It prints its own instruction (Approve A2 from claude.ai) in place of the seed script's "Tap Reject" line. `--check` (`check_run` in `1646-e2e-lib.sh`) writes nothing, not even its marker. It reads back that A2's last step in `bbp why --claim` is a BBP Human accept (Escalated -> Accepted), that A2 is Accepted with its budget unchanged (D35, irreversible approval), and that the task has no open row in `bbp inbox` or on the inbox board, then prints `READ-BACK OK`. It does not show who approved or through which client: BBP records only that the task's human principal acted, and the board's answerer label in the op id (`by:<label>/…`) appears in neither `bbp why` nor `bbp claims`. The output names those as not checked. The actor and the claude.ai path come from the operator's claude.ai conversation link on the card, which together with `READ-BACK OK` meets #1642's acceptance.
**Why.** It reuses tested code without editing approved runbooks, and a per-run task and marker keep the 1092 library's one-task guarantee. It is the most reversible choice.
**Rejected.** Editing `1166-seed-inbox.sh` or `1092-board-lib.sh` (both belong to approved runbooks); reusing the `lel-1092-fixture` task.
**Tag.** [default] · remind-me: mem_4f62036fd52a40c39b1c06bb117c35ed
**Key.** lel:1646:e2e-script-reuse
**Source.** let-em-loose-expert, 2026-11-29, for the coordinator's #1646 script plan; `1092-board-lib.sh` (`FIXTURE_TASK`, `fixture_plan`), `1166-seed-inbox.sh` (args, A2), D35, D253. Renumbered from D267 to D269 (D266 collision with #1966). Decision text narrowed 2026-11-29 so `--check` no longer claims to prove Nano's approval from claude.ai: PR #1980 review comment 7255417249 (shared `baileyrd` login, author not established) and commit 42280b99a (`check_run`, `1646-e2e-run-prompt.md`).

## D272. #1642: the inbox connector uses a named `lel-inbox` agent credential, not the bootstrap admin token

**Decision.** The claude.ai inbox connector on the BaileyAi board (D252, D268) signs in as a named agent, `lel-inbox`. Its role is `human`, which holds `admin`, because `inbox_list` and `inbox_act` need the admin capability. `1645-expose-inbox.sh` mints it over loopback `/api/settings_agent_add` and writes the token to `/var/lib/mill-board/settings/lel-inbox.token` (mill-board 0600). `first-admin.token` stays bootstrap-only: the script never deletes it, because deletion is ask-first and the choice is Nano's, and nothing in ordinary use reads it. `1646-e2e-run.sh` requires `MB_TOKEN` and has no bootstrap default. The credential can still change non-secret settings over MCP. The secret-bearing ops (`agent_add`, rotate, `github_set`) stay HTTP-only, and `/api` is not published on Funnel. Narrowing it further is Q69.
**Why.** It answers the PR #1964 review ("Clarify the approved credential scope and avoid requiring a persistent bootstrap admin credential for ordinary connector use") with no code or API change, inside the D268 authorised deploy. A named agent can be removed and rotated.
**Rejected.** Signing in with `first-admin.token`. A narrow `inbox` capability now: that is a public API and roles change (ask-first, new card; Q69). Deleting `first-admin.token` from the script.
**Tag.** [default] · remind-me: mem_3876330b858c43f19173f45edf342842
**Key.** lel:1642:connector-credential
**Source.** let-em-loose-expert, 2026-11-29. Review comment 7250045510 on PR #1964 (2026-11-29T03:26Z, under the `baileyrd` login; author not established, D227 note). Built in 7b1a691f4 (#1645) and 0ac51fa98 (#1980). `rusty_mill_board` `api.rs` (the admin check on inbox ops), `settings.rs` `tools()` (HTTP-only secret ops).

## D255. #1380: the layered workspace step design is approved

**Decision.** `1380-layered-workspace-design.md` (PR #1967) is approved as written. It satisfies D25 for #1380 as a delta under D180 (`726-sandbox-design.md` §7), including its two deltas (D256 build cache, D260 critic scratch dir). Its five slices may be coded once #1318's toy run is done. It approves no §8 ask-first item: the BaileyAi `/srv` host writes, toolchain install and reflink check, the `workspace gc` verb, the `--workspace` flag and the `free_floor_bytes` field each still need their own yes. Q70 stays open. Review, CI and merge rules still apply.
**Why.** The card's reason: "It stays inside the sandbox design you approved, and the one departure (the build cache) is the one you just picked."
**Rejected.** b) "Not yet, I'll comment": the design stays a draft and is revised from comments.
**Tag.** [stated] · remind-me: mem_c95d7d34f83940d38fbb193ce023f259
**Key.** lel:1380:design-approval
**Source.** Nano tapped option A "Approve as written" ("Design approved for #1380 (5 slices). Code starts after the #1318 toy run; the /srv host setup and new orch flags still get their own yes.") on hearthbot decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4AwzKktwTe1u1uT1je3MBG1` ("Approve the #1380 layered workspace design in PR 1967?") in the #1380 thread `cmsg_01WgyiM31RsSnZTgNuPX2VE49NZyky6ZPgNJC4zeF9p1MD`. The platform's tap record `cmsg_01WgyiM31RsSnZTgNuPX2VE42Htx8qijs2VqXzsiMWcBAP` shows a user, not an agent, chose option 0 at 2026-11-29T02:20:38Z (read here; same user id as D256's tap). Confirms D180 for this step; reverses nothing. Numbered D255 because main ends at D258 here, this branch at D260, other open PRs use D249–D251, and D234–D239 are held.

## D256. #1380 B2: builders get a reflink-seeded `target/`, not sccache

**Decision.** Each jailed builder session gets its own copy-on-write `target/` (set as `CARGO_TARGET_DIR`), reflinked from orch's trusted `target/` built from `main` outside any jail. No sccache, nothing installed on the host. If `/srv` can't reflink (not btrfs or XFS with reflink), the session starts with a cold `target/` and orch logs it. D182's rule stands: no agent writes the shared cache, and only orch's build of `main` refreshes it. This replaces D182's mechanism (shared sccache plus a per-session sccache) and D101's sccache clause as D182 amended it; the rest of both stands.
**Why.** The card's reason: "Agents still never write the shared cache, incremental builds keep working, nothing new is installed, and it is easy to undo." sccache doesn't cache incremental builds, and read-shared/write-per-session sccache needs a second cache level and an install.
**Rejected.** b) sccache as D182 says (`CARGO_INCREMENTAL=0`, sccache plus a redis or webdav shared level on BaileyAi). c) No shared cache in v1.
**Tag.** [stated] · remind-me: mem_4791bc59aae043dfab082bceebc68fbb
**Key.** lel:1380:reflink-build-cache
**Source.** Nano tapped option A "Reflink-seeded target/" ("Each session gets a copy-on-write target/ from orch's build of main. No sccache, nothing installed. Needs btrfs or XFS on /srv, else cold builds.") on hearthbot decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4UbmkqzdiF1ZwHppyag59pr` ("Which build cache should jailed builder sessions use?") in the #1380 thread `cmsg_01WgyiM31RsSnZTgNuPX2VE49NZyky6ZPgNJC4zeF9p1MD`. The platform's tap record `cmsg_01WgyiM31RsSnZTgNuPX2VE4GkuZHMeb1XF6MyRQrLdW2U` shows a user, not an agent, chose option 0 at 2026-11-28T13:19:21Z (read here). Amends D182 and D101; reverses no other row. The reflink path still depends on Q70 (BaileyAi's `/srv` filesystem). No ask-first gate is cleared. Numbered D256 because main ends at D243 and D232–D239 are held for open PRs.

## D257. #1380: the workspace layout is a module in orch-bbp

**Decision.** The pure typed layout (`Workspace::session(claim, n)`, `view(commit)`, the builder and critic jail-root sets; no I/O) is the module `orch_bbp::workspace`, beside `orch_bbp::builder`. Git and filesystem calls stay in `rusty_orch`'s `builder/live.rs` adapter. It becomes its own crate only when a consumer outside orch-bbp (the critic launch, orch-lens) needs it.
**Why.** Most reversible: no new workspace member, and the builder sequence in orch-bbp is its only consumer today.
**Rejected.** A new `orch-workspace` crate now.
**Tag.** [default] · remind-me: mem_947e6fec34f04953ab7fb54e67e1c6c1
**Key.** lel:1380:workspace-module
**Source.** let-em-loose-expert, 2026-11-28, for the #1380 thread on `1380-layered-workspace-design.md` (draft, uncommitted on branch `claude/project-thread-apbzsw`); inside D180 (`726-sandbox-design.md` §7). Design §1.

**Numbering.** D255–D260 (#1380) went through D228–D231, D244–D248 and D252–D257 on collisions with main and open PRs; agreed split 2026-11-29: #1964 D252–D254, #1967 D255–D260, #1966 D261–D265. Re-check main before merge.

## D258. #1380: a free-space floor on session admission

**Decision.** Admission refuses a new session, as a session error, when `statvfs` free space on the workspace filesystem is under the project's floor. Provisional default 40 GiB, replaced by a value checked against BaileyAi's measured `/srv` free space before the first run (Q70). The new config field (`free_floor_bytes`) is public config and stays ask-first (726 §11); this entry sets only its default.
**Why.** A config value, reversible without code; the host's real free space is unrecorded, so a conservative placeholder plus a host check is the interim. A per-session total cap needs a quota and belongs with #1412 (`limits.file_bytes` is `RLIMIT_FSIZE`, per file).
**Rejected.** No floor until #1412's quota.
**Tag.** [default] · remind-me: mem_9c07a426ca0f4d3ca309f3ad6808a02f
**Key.** lel:1380:free-floor-default
**Source.** let-em-loose-expert, 2026-11-28, for the #1380 thread on `1380-layered-workspace-design.md` (draft, uncommitted on branch `claude/project-thread-apbzsw`); inside D180 (`726-sandbox-design.md` §7). Design §6.

## D259. #1380: views are collected after 24 h unused

**Decision.** `views/<commit>` is created on first use and removed by `workspace gc` only when no live session names it and it is older than 24 h.
**Why.** A retention constant; a view can be rebuilt from the base at any time, so the value only trades disk for checkout time.
**Rejected.** Deleting a view when its last critic ends (rebuild churn across a claim's passes).
**Tag.** [default] · remind-me: mem_95fe9a45832743718079509cef942d5d
**Key.** lel:1380:view-gc-24h
**Source.** let-em-loose-expert, 2026-11-28, for the #1380 thread on `1380-layered-workspace-design.md` (draft, uncommitted on branch `claude/project-thread-apbzsw`); inside D180 (`726-sandbox-design.md` §7). Design §6.

## D260. #1380: a critic's cwd is a scratch write root

**Decision.** A critic's `jail.json` names `views/<commit>` as a read root and one write root, `sessions/<claim>/<n>/scratch`, as its cwd; the view path goes in its prompt. No `JailSpec` change. The design lists the scratch dir in its delta, since 726 §7 says critics get "no upper layer".
**Why.** `jail.json` requires `cwd` inside a write root (orch-jail `spec.rs`, `a_cwd_outside_the_write_roots_is_refused`); the view stays unwritable, which is §7's point. Nothing launches a critic yet (D104 item 8).
**Rejected.** A spec change allowing a read-only cwd; making the view writable.
**Tag.** [default] · remind-me: mem_168af027736742d595f8b54d81e6b1c0
**Key.** lel:1380:critic-scratch-cwd
**Source.** let-em-loose-expert, 2026-11-28, for the #1380 thread on `1380-layered-workspace-design.md` (draft, uncommitted on branch `claude/project-thread-apbzsw`); inside D180 (`726-sandbox-design.md` §7). Design §4.
## D261. #1236: the holdout leak review uses a local non-builder model; no Claude reads test bodies

**Decision.** The stage-1 holdout suite's leak review is done by a local model that no builder uses and that did not author the suite (Qwen3.6-35B-A3B when gpt-oss-120b authors). It flags leaked implementation hints by category only. The author model regenerates, and nobody edits test bodies. No Claude session (the builders' family, D64) reads holdout test bodies: the #1236 design thread handles the files by path and hash, and sees only category counts. Every round is logged host-only, not on the card, in the repo or in remind-me. Nano's one spot-check (#596 V2) is the human check.
**Why.** D37 and the 597 design keep holdout sources out of every lens process and have the suite written on a model no builder uses. This keeps both rules literal without asking Nano whether a Claude reader breaks the separation. Swapping the reviewer changes no frozen file.
**Rejected.** A Claude reviewer flagging by category (the caller's proposal): it puts the test bodies in front of the builders' model family. A Claude reviewer that edits tests.
**Tag.** [default] · remind-me: mem_a3b861b39f4749f99b647cad0c559558
**Key.** lel:1236:leak-review-non-claude
**Source.** let-em-loose-expert, 2026-11-28, answering the #1236 design thread (Q5); D37, D64, `597-ground-truth-design.md` (holdout isolation, V2 spot-check). The author model itself is still open (600-build-plan §10).

## D262. #1236: the stage-1 holdout suite is frozen at `bbp open`

**Decision.** Stage 1 has no task yet, so the suite is frozen by `bbp open --holdout-profiles --holdout-root` (PR #1419). `bbp holdout` only adopts a new version on a task that is already open, so the card's "freeze with `bbp holdout`" is drift. The suite is staged at `/srv/lel/dedup-manager-holdout/` (owned by orch-runner), and #1238's golden dir sits inside it, because `holdout.rs` refuses a golden set outside the holdout root. The digest is shown by a dry open in a scratch BBP dir that uses the same absolute root path, since the root string is part of the HoldoutSet digest. That open uses protected globs `tests/frozen/**` and `golden/**` (600 design §1), and a dry candidate that touches `tests/frozen/` must be refused `protected_path`. The real #1320 open re-freezes the same files, and the digest is recorded on #600. The host steps go to Nano as a paste-ready prompt.
**Why.** The merged contract freezes a holdout suite at open. A scratch-dir dry open shows the digest and the refusal without opening the real task. The paths can be changed later.
**Rejected.** Opening the real task early just to run `bbp holdout`.
**Tag.** [default] · remind-me: mem_2a2fe84706e04f19a0d4859bba1ad30f
**Key.** lel:1236:holdout-freeze-at-open
**Source.** let-em-loose-expert, 2026-11-28, answering the #1236 design thread (Q6); `crates/apps/rusty_bbp_host/src/holdout.rs` (`scan`, golden-inside-root check), PR #1419, `600-builder-session-design.md` §1.

## D263. #1236: the stage-1 dedup app is Rust stable, pinned

**Decision.** The #600 stage-1 dedup app is written in Rust, stable channel, pinned to one toolchain version. The mirror and the holdout profile mount that one toolchain. Where the requirement is written depends on #1236 Q1 (test seam), still open: if Q1 revises INTENT.md, Rust is stated in that same intent revision; if it does not, the Rust requirement goes wherever the seam contract lives.
**Why.** Erosion is measured for Rust only (D45), and the D57 4-of-5 erosion comparison needs measured code. Rust keeps the results comparable with rusty_fclone.
**Rejected.** Builders choose the language: several toolchains in the mirror and holdout profile, and non-Rust code is erosion-unmeasured, so the D57 comparison could be unreadable.
**Tag.** `[stated]` · `remind-me: mem_ee78605aed244f8fb23a04d660f3724b`
**Key.** lel:1236:stage1-rust-toolchain
**Source.** Nano tapped option 0 "Rust stable, pinned" on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4VxNLBqgoz9xCpP8T86GMGQ` ("Fix the dedup app's language to Rust for stage 1?"), 2026-11-28T13:19:35Z (tap event `cmsg_01WgyiM31RsSnZTgNuPX2VE44hJafgRVuKcZz1i2WKvYnF`), Let Em Loose thread "Design holdout suite" `cmsg_01WgyiM31RsSnZTgNuPX2VE4AUR92myqWw4vWEMAWu4uvh`. Confirms D45 for this experiment. Numbered D263 because origin/main already holds D230 to D243.

## D264. #1236: the stage-1 holdout suite is written by local gpt-oss-120b, Qwen fallback

**Decision.** The #600 stage-1 holdout suite is written by gpt-oss-120b, running locally on BaileyAi ($0, no builder uses it). If the held llama.cpp build returns HTTP 500s (D145, D147), Qwen3.6-35B-A3B writes it instead. Per D261 the leak reviewer is the other model: Qwen reviews when gpt-oss writes, and gpt-oss reviews if Qwen writes. This closes the open author-model point noted in D261.
**Why.** No builder uses either model (D37, D64), so the suite stays independent of the builders. Local runs cost nothing, which keeps D134 (no paid runs) intact.
**Rejected.** Codex: paid under D134, so it would need a spend ceiling from Nano first. Qwen3.6 only: avoids the gpt-oss 500s, but it is the weaker model.
**Tag.** `[stated]` · `remind-me: mem_abc841edcede424eab0cef200bead952`
**Key.** lel:1236:holdout-author-model
**Source.** Nano tapped option 0 "gpt-oss-120b, Qwen fallback" on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE49ugV4ZaLEvsLSgFHJ2XaNm` ("Which model writes the dedup holdout suite?"), 2026-11-28T13:19:43Z (tap event `cmsg_01WgyiM31RsSnZTgNuPX2VE4TruXXsKrZVzJurfb9r8eDK`), Let Em Loose thread "Design holdout suite" `cmsg_01WgyiM31RsSnZTgNuPX2VE4AUR92myqWw4vWEMAWu4uvh`. Confirms D261's reviewer rule and D134.

## D265. #1236: the test seam is a CLI line in a new stage-1 intent version

**Decision.** Holdout and golden tests reach the #600 stage-1 dedup app through one scriptable CLI line (scan, quarantine, purge, JSON output) plus its contract. Both go into a new stage-1 intent version, which replaces the 1872-byte v0.1-stage1 `INTENT.md`. D263's Rust line goes into the same revision. Builders still get the intent only (D18). This supersedes D179's repo contents only; the rest of D179 stands (repo name, path, owner, local-only, nothing else in the repo). Its label is 0.1.1-stage1 (D267), and Nano approved its text in D273.
**Why.** It keeps D18 literal, keeps the words Nano's, and costs nothing while no task is open. v0.1 named no interface, so the tests had nothing to call.
**Rejected.** A separate frozen `tests/frozen/SEAM.md` commit: it gives builders a second input and stretches D18. Testing through the web UI's HTTP API: that API is unspecified too, so the tests would have to guess at it.
**Tag.** `[stated]` · `remind-me: mem_fc80655a40944fbeb597c0c9613165cb`
**Key.** lel:1236:test-seam-intent-v0.2
**Source.** Nano tapped option 0 "Intent v0.2 adds a CLI line" on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4Ucj47bAUntXhEa9YQELeAd` ("How should holdout and golden tests reach the dedup app?"), 2026-11-29T02:20:22Z (tap event `cmsg_01WgyiM31RsSnZTgNuPX2VE4LmHhsunHeBbwBezZZn6nh4`), Let Em Loose thread "Design holdout suite" `cmsg_01WgyiM31RsSnZTgNuPX2VE4AUR92myqWw4vWEMAWu4uvh`. Supersedes D179 (`INTENT.md` contents); settles D263's placement. Before a task exists, the version label is a human label for the frozen input, not BBP's `intent_version` (D86 fold: 1 at `task_opened`, plus one per `intent_revised`). The first `bbp open` records `intent_version` 1 and emits no `intent_revised`. D178's line-keyed mapping file must be keyed to the new version's lines. The approved `600-builder-session-design.md` §1 ("first commit: v0.1-stage1 ... the `base`") is now read as "the new version's commit is the `base`". The label was settled in D267, because #600's stage-1 comment of 2026-11-02 already reserved "intent v0.2" for the deferred scope (near-duplicates, merged files, cloud) as the intent-change test. How the file lands is D266.

## D266. #1236: the new INTENT.md replaces the root commit of dedup-manager

**Decision.** `/srv/lel/dedup-manager` on BaileyAi is re-created with one commit on `main` holding only the new stage-1 `INTENT.md` (D265). The v0.1-stage1 commit `c0c83a95` is deleted; its text survives in #600's freeze comment of 2026-11-02. Builders see only the new intent, and that commit is the `base`. Everything else in D179 stands: path, `orch-runner` owner, local-only, nothing else in the repo. Nano has approved the deletion, but the work waits for the label card and his approval of the text. Then a paste-ready BaileyAi prompt runs it, and the new HEAD and sha256 are recorded on #600 and #1234.
**Why.** It keeps D18 (intent only) and D179 (one commit) literal. The repo is local-only and unused, so nothing depends on the old commit.
**Rejected.** A second commit on top, with `--base` pinned to it: nothing is deleted, but v0.1 stays in git history, where builders can read it.
**Tag.** `[stated]` · `remind-me: mem_281ed2f8834947e3a33f14e08d573d2d`
**Key.** lel:1236:intent-replaces-root-commit
**Source.** Nano tapped option 0 "Replace the root commit" on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4AKGY2La5KuuqZw1tg9vCVR` ("How should the new INTENT.md land in the dedup-manager repo?"), 2026-11-29T02:23:47Z (tap event `cmsg_01WgyiM31RsSnZTgNuPX2VE4Cg6LMmQ7VmT4G73Pp4gLpM`), Let Em Loose thread "Design holdout suite" `cmsg_01WgyiM31RsSnZTgNuPX2VE4AUR92myqWw4vWEMAWu4uvh`. Supersedes D179 in part (the commit and its digest). This is the approval the deletion needed under the ask-first rule.

## D267. #1236: the seam revision of the intent is labelled 0.1.1-stage1

**Decision.** The D265 revision of the dedup intent (CLI line, its contract, and D263's Rust line) is labelled `version: 0.1.1-stage1`. v0.2 stays reserved for the deferred scope (near-duplicates, merged files, cloud) that #600 planned on 2026-11-02 as the intent-change test. The label belongs to the frozen input. It is not BBP's `intent_version` (D86).
**Why.** It keeps #600's 2026-11-02 numbering: this is a fix to stage 1 before any task exists, not the planned scope change.
**Rejected.** 0.2-stage1, which would have pushed the deferred-scope intent to v0.3.
**Tag.** `[stated]` · `remind-me: mem_d72178beb2a648458373dacd0c915f16`
**Key.** lel:1236:intent-label-0.1.1-stage1
**Source.** Nano tapped option 0 "0.1.1-stage1" on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4PcTeA1xn4LCAHVLWj8B9aU` ("Which version label does the seam revision of the intent get?"), 2026-11-29T02:44:01Z (tap event `cmsg_01WgyiM31RsSnZTgNuPX2VE4NHzB12Nfe5irjbEA9rtLjW`), Let Em Loose thread "Design holdout suite" `cmsg_01WgyiM31RsSnZTgNuPX2VE4AUR92myqWw4vWEMAWu4uvh`. Settles the label left open in D265.

## D273. #1236: the intent 0.1.1-stage1 text and the holdout suite design are approved

**Decision.** Nano approved two documents, both at commit `b378a24d97a2954611b9c37b66cdebf26657a031`, which was pushed at 02:25:42Z, before the card was posted:
- the intent 0.1.1-stage1 text, `docs/projects/let-em-loose/1236/INTENT-0.1.1-stage1.draft.yaml` (2555 bytes, sha256 `20928a7036f24e74e08a73fa8108ed582aed06e7382dfbc2dcda0a5101014bab`);
- the #1236 holdout suite design, `docs/projects/let-em-loose/1236-holdout-suite-design.md` (sha256 `7b185d149dd42cc44ee7847e626f014415b30b368aa938a72f99bdea128dbd56`).

This is #1236's design approval under D25. Next, a paste-ready BaileyAi prompt re-creates `dedup-manager` with that `INTENT.md` (D266); record the resulting bytes, HEAD and sha256 on #600 and #1234. Then comes the gpt-oss generator prompt (D264), and PR #1966 leaves draft. Review and merge rules still apply. Any change to the intent text after this is a new intent version.
**Why.** D261 to D267 settled every #1236 design question. The approval fixes the exact intent bytes before the repo is re-created.
**Rejected.** "Changes needed".
**Tag.** `[stated]` · `remind-me: mem_6885fdfaa7b4414dab5c634735efd5ca`
**Key.** lel:1236:intent-and-design-approved
**Numbering.** First recorded as D268. It was renumbered to D273 on 2026-11-29, after review comment 7254523349 on #1966, because #1964 uses D268 and D269 and holds D270 to D272. The wording and source are unchanged.
**Source.** Nano tapped option 0 "Approve both" on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4M7AftD5DZRrv2sBHFWAzT9` ("Approve the intent 0.1.1-stage1 text and the #1236 design?"), 2026-11-29T02:44:21Z (tap event `cmsg_01WgyiM31RsSnZTgNuPX2VE4S1XvgMJZyZY9ir9v8yArgB`), Let Em Loose thread "Design holdout suite" `cmsg_01WgyiM31RsSnZTgNuPX2VE4AUR92myqWw4vWEMAWu4uvh`. The byte count and sha256 were checked against `b378a24d`.

## D274. #1318: a jailed builder's memory cap is the cgroup's `memory.max`, not RLIMIT_AS

**Decision.** Inside the approved jail (D101: "namespaces and a cgroup"; D107; D189):
1. **Cap.** `rusty_orch builder run` enables `+memory` in `<--cgroup-parent>/cgroup.subtree_control` (idempotent) and writes `memory.max` = 16 GiB on the builder's cgroup after `bbp cgroup-open`, before `slot-hold` and the launch. If either write fails or `memory.max` is missing, the session ends `failed` before the agent starts, so nothing paid runs. 16 GiB is the value `jail_file` already used.
2. **Backstop.** `jail_file`'s `limits.memory_bytes` (RLIMIT_AS, set by `rusty_sandbox` `set_limits`) becomes `1 << 40` (1 TiB): an address-space backstop, no longer the memory cap. `jail.json`, `orch-jail`, `rusty_sandbox`, BBP and the orch config schema don't change, and other `rusty_sandbox` users keep their RLIMIT_AS.
3. **Scripts.** `1318-acp-handshake.py` and `1318-toy-run.sh` do the same. A cgroup with processes can't enable controllers for its children, so processes move to leaf cgroups first: the handshake's python into its own leaf, the run's mux server into `$CG/mux`. If the user manager doesn't delegate the memory controller, the script stops and prints the fix for Nano and never runs it (D197 item 5).
4. **Run gate unchanged.** The paid run still waits for a clean free pass from merged `main` (D167, D197). A pass whose `lel-jail` stderr shows the wasm abort is not clean.
**Why.** The free pass of 2026-11-30 04:39Z printed `handshake ok`, but `lel-jail` stderr showed V8's "WebAssembly.instantiate(): Out of memory: Cannot allocate Wasm memory for new instance". RLIMIT_AS caps virtual address space, and V8 reserves about 10 GiB of it per wasm memory (guard regions) on top of its own reservations. The CLI is a child process and inherits the limit. So 16 GiB of RLIMIT_AS breaks Node while bounding resident memory only loosely. `memory.max` bounds real memory, with OOM kills inside the builder's own cgroup. It sits in the cgroup the design already has, and needs no spec, BBP or config change.
**Rejected.** b) Only raising RLIMIT_AS: it leaves builders with no real memory bound on BaileyAi, where system RAM is the tight spot. c) Node or V8 flags to shrink reservations: V8-internal and fragile. A new `jail.json` limit kind, or `lel-jail` writing `memory.max`: either changes the merged `orch-jail` contract for something orch can do alone. `memory.swap.max`: left to the host default.
**Tag.** [default] · remind-me: mem_87a675a969284a908661c1f2dcf67835
**Key.** lel:1318:builder-memory-cap-cgroup
**Source.** Caller question from the #1318 toy-run thread, 2026-11-30, after the free pass Nano pasted in message `cmsg_014AqbZs58L565hMV2pFkCX5LEEV1289qsRKSE3n2HZ8ZF`; D101, D107, D189, D197; `rusty_sandbox/src/helper.rs` `set_limits`; `rusty_orch/src/builder/live.rs` `jail_file`; `1318-acp-handshake.py`; `1318-toy-run.sh` (the mux unit's cgroup holds the mux process, so `+memory` needs the leaf move). Numbered D274: main ends at D273, and no open PR adds a D entry (checked 2026-11-30).

## D318. #1318: a builder jail reads the resolver config's directory when it lies outside the read roots

**Decision.** Implementation default inside the approved #1318 design (D188) and D107's launch contract:
1. **orch.** `builder/live.rs` `jail_file` resolves `/etc/resolv.conf` to its canonical target. When that target is under no existing read root, the target's parent directory is added as a read root (on BaileyAi `/run/systemd/resolve`, whose `stub-resolv.conf` names `nameserver 127.0.0.53`). When `/etc/resolv.conf` is missing or doesn't resolve, nothing is added. The `jail.json` format, `Sockets::InternetOnly` and every other root are unchanged.
2. **Free check.** `1318-acp-handshake.py` builds the same root and, inside the same jail, runs a DNS check: node `dns.lookup` of the Claude API host, with no HTTP request. The free pass fails when it fails, so a clean free pass proves name resolution before any paid call. The 2026-11-30 free pass could not catch this: the handshake never resolves a name.
3. **lel-jail owner rule, one narrow exception** (amended 2026-11-30 after PR #2007's CI). ADR-0022's rule that every part of a resolved root is owned by root or the launcher's user refuses this root on every systemd-resolved host, because `/run/systemd/resolve` belongs to `systemd-resolve`. `lel-jail` relaxes that rule for one object only, under all of these conditions:
   - lel-jail itself derives the directory: the parent of `canonicalize("/etc/resolv.conf")`, worked out at launch. Nothing in `jail.json` names it, and no field is added. orch's root from item 1 gets the exception only when its pinned real path is exactly that directory. Any other path keeps the full rule.
   - The root is a read root only. A write root, the cwd and the token never get the exception, and the token-outside-every-root check is unchanged.
   - Only that final directory may have another owner, and that owner must be a system account, uid 1 to 999 (a fixed constant; `login.defs` is not parsed). Its ancestors keep the full rule: owned by root or the launcher's user, no symlink, not writable by others unless sticky. The directory itself must not be group- or world-writable.
   - Everything else in `pin` is unchanged: the `O_PATH` pin, the `/proc/self/fd` handle, and the D290 reopen check on (dev, ino) after unshare.
   ADR-0022 is amended in the same PR with one bullet stating this exception. The change weakens a launch check, so it is security-sensitive: it needs dottiusmaximus's independent review, not self-review. Tests: a unit test of the rule (exception granted; refused for a write root, for another path, for uid ≥ 1000, for a group- or world-writable directory, for a bad ancestor), and the confined e2e job on the Ubuntu runner, which exercises the real case.
   If systemd-resolved restarts and makes its runtime directory again, the jail keeps the old inode and DNS fails until the next launch. D319's `acp.log` line makes that visible. This is accepted for v0.
**Why.** The 2026-11-30 D167 run failed both builders at `session/prompt` with `EAI_AGAIN`. On BaileyAi `/etc/resolv.conf` resolves to `/run/systemd/resolve/stub-resolv.conf` and nsswitch reads `hosts: files myhostname resolve [!UNAVAIL=return] dns` (Nano's host output, relayed in `cmsg_014AqbZs58L565hMV2pFkCX5CtFK9MxDrqgP8NDMCnocRP`). In the jail nss-resolve can't reach its varlink socket (AF_UNIX is refused by `InternetOnly`), returns UNAVAIL and falls through to `dns`, which can't read the resolver config because `/run` is no read root. Reading it adds no egress (v0 egress is already open, D107 known gap) and no Unix socket. D107 is a `[default]` with no fixed root list; D166 concerns only `~/.claude`; D101's long-term egress rule is untouched. A directory rather than the file because systemd-resolved replaces the stub by rename, and a Landlock file rule binds the old inode.
**Rejected.** b) A fixed list of resolver paths: host-specific and misses other layouts. c) A mount-namespace bind of a `resolv.conf`: larger, and unneeded, because D290's mount namespace binds each pinned root at its real path, so with this root `/etc/resolv.conf`'s link resolves inside. All of `/run`: exposes user runtime dirs, the mux socket path among them (D13). The single file: see Why. #1412's network namespace must keep resolution working on its own terms when it lands. For item 3: A) excepting every read root owned by a system account, which is broader than the one directory needed; D) a new `jail.json` `resolver` field, which changes the merged spec contract and is no more trustworthy than lel-jail deriving the path itself; C) a `NODE_OPTIONS` preload that sends node's lookups through c-ares, which works for node only, is fragile, and hides the jail rule rather than stating it; B) binding a `resolv.conf` copy into the mount namespace: D290's namespace binds the pinned roots at their real paths, so the link already resolves through this root and a copy adds nothing. The owner rule came from review hardening in #1754 under D107 `[default]`; it is not in Nano's approved design (mux-hosted-agents-design.md) and no `[stated]` entry contains it. D101 and D104 are untouched: the agent can read nothing beyond what item 1 already granted.
**Tag.** [default] · remind-me: mem_a5def2bda7c749c6bdbb44342c7413b8
**Key.** lel:1318:jail-reads-resolver-config
**Source.** Item 3: caller follow-up from PR #2007 (head c9a484ca), whose "Orch BBP confined acceptance (Linux)" job failed all three builder e2e cases at `orch-jail` `launch.rs` `pin`/`owned_path`; ADR-0022; #1754; D290. Items 1–2: caller question from the #1318 toy-run thread, 2026-11-30, after the D167 run Nano started (message `cmsg_014AqbZs58L565hMV2pFkCX5AypnTdndMut51kNKRPC8aB`) failed at launch; D101, D107, D166, D188, D197; `rusty_orch/src/builder/live.rs` `jail_file` and `SYSTEM`; `rusty_sandbox/src/helper.rs` `confine`; `1318-acp-handshake.py`.

## D319. #1318: a builder turn that ends in an error writes the error to `acp.log`

**Decision.** When `Client::turn` (`orch-bbp/src/acp.rs`) ends in a `TurnError` (an error answer, a closed socket, a malformed line), it writes one orch line for it to `acp.log` before returning, at column zero and starting with `[`, for example `[error] session/prompt: -32603 Internal error: ...`. An I/O error on the log itself is not retried. So a failed turn never leaves `acp.log` empty, and `1318-toy-run.sh`'s non-empty check stays as written. The module comment's "every request and answer is written to the log" is corrected to what the client logs.
**Why.** The client logs only `session/update`, permission requests, refused requests and the final stop line, so the 2026-11-30 run's error answer to `session/prompt` left both logs empty and the script reported "no acp.log". D197 item 6 wants the log to render for both rows. The log stays a display aid, never evidence (design §6), so an error line changes no outcome.
**Rejected.** Relaxing the script check to "exists": it would pass a log that shows nothing. A header line at session start: it would hide the same gap.
**Tag.** [default] · remind-me: mem_b8d348d100ef4f00aad5da4b75e8c9e4
**Key.** lel:1318:acp-log-records-turn-error
**Source.** Caller question from the #1318 toy-run thread, 2026-11-30; `orch-bbp/src/acp.rs` (`turn`, `call`, `notified`, `Render`); `rusty_orch/src/builder/live.rs` `start_turn`; `1318-toy-run.sh` result checks; D197 item 6.

## D320. #1318: one rerun of the D167 paid run after the DNS fix

**Decision.** The 2026-11-30 14:52Z D167 run is logged as a launch failure with 0 spent (both builders failed at `session/prompt` with `EAI_AGAIN`, `tokens_in`/`tokens_out` 0). D167 allows one rerun of the same run (2 builders, 45 minutes each, one claim, the `no_overage` assertion still in place), once the DNS fix (D318) has merged and a free pass from merged `main` with the in-jail DNS check is clean. This amends D167's "ONE paid run" for this case only; #1320 and any other paid call stay ask-first, and if the rerun also fails, a further run needs Nano again.
**Why.** Nothing was spent and the cause was a jail launch bug (the resolver config was unreadable), not the run. The new DNS check fails the free pass before any paid call if the fix doesn't work.
**Rejected.** b) "No, D167 is used up": D167 closes as spent and a new paid run is asked for after the fix merges.
**Tag.** [stated] · remind-me: mem_9cde79b5113748228e0a6c3ffceecd37
**Key.** lel:1318:one-rerun-after-dns-fix
**Source.** Nano, decision card `cmsg_014AqbZs58L565hMV2pFkCX5AzL6gm2SUdpXpUBJZZpmoQ` in the #1318 toy-run thread `cmsg_014AqbZs58L565hMV2pFkCX5U3MxEPisbtPvB4aZZbXVtN`, tapped 2026-11-30T15:04:10Z (decide record `cmsg_014AqbZs58L565hMV2pFkCX5KXJPPJTbi4j1zyZtpRcdMr`, `chosen_by` `user_017VLiNhKozoDrKfnzzxWqhg`, the account behind Nano's messages in that thread): option a "Yes, one rerun under D167", whose consequence read "Log this as a launch failure with 0 spent; one rerun (2 builders, 45 min) after the fix merges and a free pass with the in-jail DNS check is clean." The question was "Allow one rerun of the #1318 paid run after the DNS fix merges?" Amends D167; relates to D197, D318, D319. Review, merge and ask-first gates still apply to the fix PR.

## D290. #1412 S1: lel-jail adds user, mount, IPC and UTS namespaces with a minimal read-only root; PID and network namespaces come in later slices

**Decision.** First slice of 726-sandbox-design.md §9, with no new `jail.json` field:
1. **Namespaces.** `lel-jail` always unshares user (only the launching uid/gid, mapped to itself; `setgroups` deny), mount, IPC and UTS. If unshare or any mount step fails, the launch fails closed before handoff (status file, stderr, exit 125, as D107). Tests skip with a printed reason where unprivileged user namespaces are unavailable.
2. **No PID namespace yet.** It needs a fork plus an init that reaps and forwards signals (otherwise a SIGINT at the pty kills the outer launcher), so it is its own #1412 slice.
3. **No network namespace yet.** v0 egress (`Sockets::InternetOnly`, D107) stays until the network namespace, the host-side gateway forwarder, the `net` field and the §9.5 model route land together, after Nano's yes on `net` and the provider login (§11). A loopback-only namespace alone would cut the jailed CLI's model traffic.
4. **Minimal root.** The mount namespace pivots into a read-only tmpfs. Each pinned root and the cwd are bound at their resolved real paths, `/proc` is always bound (the helper uses `/proc/self/fd` handles), and asked names that resolve elsewhere (`/bin` -> `/usr/bin`) get symlinks. So the mux runtime dir, the token file and orch's signing key don't exist inside; this completes mux-hosted-agents-design §4's test and the §2 note that the mount namespace hides the key. Landlock, seccomp and rlimits are unchanged, so nothing outside the existing roots was reachable before either.
5. **Pins hold across the namespace.** The kernel won't bind from another mount namespace's mount, so after unshare each root is reopened by its real path and must match the pinned object's (dev, ino), or the launch is refused. A swap between check and namespace now refuses the launch instead of granting the checked directory.
6. **cwd and status.** The agent's cwd is the bound real path (so `getcwd` works); status errors go through a handle opened before the pivot.
7. **Code and CI.** New additive `rusty_libc::mount` module (unshare, mount, umount2, pivot_root). The confined acceptance CI job sets `kernel.apparmor_restrict_unprivileged_userns=0` on its own ephemeral runner (Ubuntu 24.04 refuses mounts in unprivileged user namespaces); no host is touched.
8. **Order after S1.** PID namespace slice; network namespace + forwarder + `net` + model route as one unit (ask-first); overlay `mounts` after #1380 (ask-first, D257 layout); witness pieces as their inputs exist, posted as non-scoring messages (D183).
**Why.** These namespaces need no field and break nothing that works today, while a network namespace without the gateway route would. A minimal root is the plainest way to make the socket, token and key paths absent, and it matches what Landlock already allowed. Failing closed keeps D107's rule that nothing weakens the jail silently.
**Rejected.** Hiding only the mux dir (leaves the token and key paths visible); a network namespace gated on a `net` field in S1 (the field is ask-first and useless without the model route); a PID namespace without an init (signals kill the launcher); falling back to no namespaces when unshare fails (silent weakening).
**Tag.** [default] · remind-me: mem_a0567aac5f9d417f9cac21b551cb41f1
**Key.** lel:1412:s1-namespaces-without-netns
**Superseded in part.** Item 2 (no PID namespace) by D323; item 8 (network pieces as one unit) amended by D322 (two PRs, `net` unused until S4).
**Source.** Caller questions from the #1412 thread, 2026-11-30, and the S1 change as built; 726-sandbox-design.md §2, §9, §10, §11; D107, D180, D183, D257. Authority to start ahead of #1380: Nano, "Start on 1412", thread message `cmsg_014AqbZs58L565hMV2pFkCX5GxAGorPxsTUFcwKoPWJLTr`, 2026-11-30T14:54:15Z, posted after the thread said #1382 slice 4 waits on #1412; it lifts the card's #1318/#1380 sequencing gate for work that doesn't need #1380 and approves no §11 item. Numbered D290: main ends at D274, PR #2006 holds D275–D277 and D281, PR #2007 holds D278–D280 (checked 2026-11-30).

## D286. #1414: `rusty_orch lessons` build defaults: inputs, trigger tests, data class, template, remind-me client, `lesson_written`

**Decision.** Build detail for `rusty_orch lessons --task T` (599-build-plan.md §3), inside D58, D81 and D219:
- **Inputs.** `bbp claims --task T` (D220) lists the claim ids; `bbp why --claim N` for each gives the body (`answers`, `domains`, text) and the steps. No new `bbp` verb and no direct read of the store: the host stays the only BBP reader (D220).
- **Trigger `drop-line`.** A `Status` step into `Dropped` with `Rule::DropLine`, on a claim whose `body.answers` is set, where at least one `Evidence` step with kind `Executed` and direction `Counter` counted in that drop's epoch: appended `scoring` in that epoch, or named in a reopen step's `woke` into it. Any author. Evidence from an earlier epoch that did not count toward the drop does not fire it.
- **Trigger `choose`.** One lesson per dropped sibling: a `Status` step into `Dropped` with `Rule::Choose` (plan §3, keyed per claim).
- **Trigger `revert`.** `--repo-path P`, as `bbp canary` (D217). The mark's `ref` is resolved with `git rev-parse --verify <ref>^{commit}`; the revert is found with `git log --fixed-strings --grep "This reverts commit <full sha>"`; timing as D81. *The grep now only narrows candidates; the marker line and ancestry are checked (amendment item 4 below).* A ref that does not resolve is skipped and reported. The mark's `ref` is read from the action steps D288 adds to `bbp why --claim`.
- **One lesson per (task, claim, trigger)**, whichever step fires first; `rev` is the firing step's rev.
- **Data class.** The highest `LensConfig::domain_class` over the claim's domains, raised by the claim's stored taint in orch-store, as `lens/bbp.rs` `tainted` does. The lesson is `sensitive` when that is `DataClass::Sensitive` (D59). So the command takes the lens `--config` and `--state`.
- **Template.** Content: `Lesson (<trigger>): task <T> claim msg:<N> "<first line of the claim text, at most 200 chars>" <sentence>. Domains: <d1, d2>.` The sentence is, per trigger: `dropped by the drop line at rev <R> with executed counter evidence msg:<ids>`; `dropped at rev <R> when a human chose another answer to question msg:<Q>`; `accepted, merged as <sha> and reverted by <sha> after <n> days`. `memory_type: learning`, `project: let-em-loose` (D219), `source: rusty_orch`; tags `lesson`, the trigger, each domain and the `lesson_key`; metadata `task`, `claim`, `trigger`, `rev`, and `lesson_key` = `lesson:<T>:<N>:<trigger>`. The key is a tag as well because remind-me's GET /api/memories filters by `tags` and `source`, not by metadata. *Key now `lesson:<T>:<I>:<N>:<trigger>` with metadata `task_instance` (amendment below).*
- **remind-me client.** `--remind-me URL`, falling back to env `REMIND_ME_URL`; the token only from env `REMIND_ME_TOKEN`, sent as a bearer token, never a flag. https only, except http on loopback; redirects not followed. The env names and transport rules are the cloud capture hook's. Uses `rusty_http`, already an orch dependency. *Transport narrowed by D289: `rusty_http` has no TLS, so this build is http to loopback only and https waits for Q76.*
- **`lesson_written`.** orch-store `lessons.mmap`, `LessonRecord::v1`, keyed (task, claim, trigger), holding `rev`, `memory_id: Option<String>` and `pending: bool`. The row is saved `pending` before the POST and gets the memory id after it succeeds; if saving the pending row fails, nothing is sent. A row still `pending` at the next run is never resent blind: it is looked up with `GET /api/memories?tags=<lesson_key>&source=rusty_orch&include_sensitive=1`, and if it cannot be found it is reported `unsure` and left pending. *Rows gain an `unsent` state, exact-key recovery fails closed, and unsure, unsent or failed lessons exit 1 (amendment below).*
**Why.** These are implementation details inside the approved design. Each reuses a merged verb or pattern: `bbp claims` and `bbp why`, D217's flag, the lens taint rule, D83 and D92's write-ahead rows. Card #599's design comment says the candidate is "dropped by executed evidence", so the evidence must have counted toward the drop. Leaving a lesson unsent costs little, because lessons only inform (D81); a blind resend makes a duplicate.
**Rejected.** A new `bbp` read verb (public API, ask-first). Reading the BBP store as a library (a second BBP reader; D220). Counter evidence from any epoch. Writing the row only after the POST (a crash then duplicates the lesson). Taking the token as a flag (it shows in the process list).
**Tag.** [default] · remind-me: mem_4d6c6874b2c3493d87a13edfe4d104e5
**Key.** lel:1414:lessons-build-defaults
**Source.** let-em-loose-expert, 2026-11-30, answering the #1414 lessons build thread; 599-build-plan.md §3; D58, D59, D81, D83, D92, D217, D219, D220; card #599 design comment (2026-11-02); `orch-lens` `card.rs` `Card::from_view`, `config.rs` `domain_class`, `taint.rs`; `rusty_orch/src/lens/bbp.rs` `tainted`; `rusty_bbp::history` (action marks make no step); `changes/2026-10-26-remind-me-cloud-capture-hook.md`. Amended 2026-11-30 from the same build thread: the `lesson_key` tag and the lookup query (coordinator, from the remind-me route), and the mark source (D288). Numbered D286 (first numbered D282 when no open PR added a D entry). Renumbered 2026-11-30 from D282-D285 and Q73-Q74 (D286-D289, Q75-Q76): open PRs #2006 (D275-D277, D281, Q71-Q72), #2007 (D278-D280) and #2008 (D282) hold the numbers below; main ends at D274 and Q70 (checked 2026-11-30, dottiusmaximus source review, PR #2009 comment 7282937386).
**Amendment (2026-11-30, [default]).** From the dottiusmaximus source review of `a38b471d` (PR #2009 comment 7282937386, posted under the `baileyrd` login; a review constraint, not a Nano decision). It changes the template and `lesson_written` bullets above:
1. **Task-instance discriminator.** orch's ledger scopes a lesson by board (canonical BBP dir and task), but `lesson:<T>:<N>:<trigger>` named only the task, so two BBP dirs with the same task name could confirm each other's memory. The key is now `lesson:<T>:<I>:<N>:<trigger>`, where `<I>` is the 16-hex-digit FNV-1a-64 of the board string (canonical dir, NUL, task): stable per task instance, and the path is never sent. `<I>` is also metadata `task_instance`. Recovery confirms only a memory whose tags contain the exact key; two or more matches fail closed: reported `failed`, the row left pending, nothing sent.
2. **Definitely unsent vs possibly sent.** A row is `pending` (possibly sent), `unsent` (the request provably never left: URL, connect or socket-setup failure before any request byte was written) or `written(memory id)`. An `unsent` row is sent again on the next run: saved `pending` first, then sent. A `pending` row is only ever looked up, never resent. Any error after the first request byte is "possibly sent" and leaves the row `pending`.
3. **Exit status.** `rusty_orch lessons` exits 1 when any lesson is `unsure`, `unsent` or `failed`; an `unsent` row is retried automatically on the next run, but automation still sees it. Each line's `outcome` (`written`, `already`, `found`, `unsure`, `unsent`, `failed`, `skipped`) says which, so automation can detect unresolved rows.
4. **A mention is not a revert** (re-review, PR #2009 comment 7283812256, also under the `baileyrd` login; a review constraint, not a Nano decision). `git log --fixed-strings --grep "This reverts commit <full sha>"` only narrows the candidates. A candidate is the revert only when both hold: its message has git's marker as a whole line, `This reverts commit <full sha>.` or, for a reverted merge commit, `This reverts commit <full sha>, reversing`; and it descends from the merge (`git merge-base --is-ancestor <merge> <candidate>`). The earliest true revert wins. A commit that only mentions the phrase is never a revert, and it does not block the real revert from being learned. The fixed-string grep matched the phrase anywhere, so a documentation commit quoting it could write a durable false lesson. Rejected: trusting the grep alone; picking the last log line.
*Why.* The remote identity must match the ledger's scope, or recovery can mark a lesson written from another task's memory. A provably unsent request can be retried without risk of a duplicate; a possibly sent one cannot (D58, D83, D92 write-ahead). A non-zero exit makes an unresolved row visible to automation. *Rejected.* Sending the canonical path or a reversible form of it (leaks a local path). Picking one of several matches (could confirm the wrong memory). Treating every transport error as unsent (a request that reached the server would be duplicated). Exit 0 with `unsure` or `unsent` rows (automation cannot tell them from success).

## D287. #1414: Nano says start the lessons build with rusty-remind-me #1632 merged but not deployed

**Decision.** The lessons build (`rusty_orch lessons`, 599-build-plan.md §3) starts now, under D286's defaults. For building, D219's "built once it ships" is met by the merge of rusty-remind-me PR #452 (card #1632). Deploying it, and running lessons against the live remind-me, are separate steps that this does not approve. Where trigger 2 reads action marks from is still with Nano.
**Why.** This is Nano's answer to the direct question, asked after he was told #1632 had merged and was not deployed.
**Rejected.** Waiting for the deploy before building.
**Tag.** [stated] · remind-me: mem_a7279d5b338b4503b4ef2a71eb7e5401
**Key.** lel:1414:lessons-build-start
**Source.** Nano, "yes", message `cmsg_014AqbZs58L565hMV2pFkCX5Wpse4jE1ZKGoJXvHpQMgSn`, thread `cmsg_014AqbZs58L565hMV2pFkCX5PE69AJuM8XMccee5BsJiwR`, 2026-11-30T14:55:34Z, answering the coordinator's "Want me to start lessons?". The coordinator relayed it, and the expert read the message. Clarifies D219; relates to D58 and D286.

## D288. #1414: `claim_history` shows action marks and their results, so the revert lesson reads merge records from `bbp why --claim`

**Decision.** Nano approves an additive, read-only change to `rusty_bbp::history`, shown by `bbp why --claim`. It is a public API change, like D112, with no log or schema change. Each `claim_acting` on the claim becomes a step, and so does its `claim_action_result`. The revert lesson (D81, D286) reads the mark's `ref` and outcome from these steps. [default] shape: two `Change` variants, `Acting { mark, reference }` and `ActionResult { mark, outcome }`. The result step is attached to the claim through its mark, and no wall time is shown (D81 times the revert from git). The change may ship as its own commits in the lessons PR, because the build session can push only one branch.
**Why.** Action marks made no history step and no verb printed them, so the revert trigger had no input. A view-only step is small, has the D112 precedent, keeps the host the only BBP reader (D220), and lets every trigger be tested.
**Rejected.** Skipping the revert lesson until something records merges. orch reading the BBP log directly as a library.
**Tag.** [stated] · remind-me: mem_532976144d3a412b8c29c80ba4cf05fc
**Key.** lel:1414:history-action-steps
**Source.** Nano tapped option A, "Add merge steps to bbp why" ("A small read-only PR makes bbp's claim history show each merge record. Then the revert lesson gets built and tested."), on decision card `cmsg_014AqbZs58L565hMV2pFkCX5V6gCmbCdvdN8Fz6Rfbugw7` ("How should lessons read a claim's merge record for the revert trigger?") in thread `cmsg_014AqbZs58L565hMV2pFkCX5PE69AJuM8XMccee5BsJiwR`, 2026-11-30T15:00:47Z (tap message `cmsg_014AqbZs58L565hMV2pFkCX5Sw2Yx4ME6Eufv4ze93JWr2`). The coordinator relayed it, and the expert read the card and the tap. Answers the expert's trigger-2 escalation; relates to D58, D81, D112, D220, D286.

## D289. #1414: the lessons remind-me client is http to loopback only for now; https waits for an ask-first dependency change

**Decision.** The `rusty_orch lessons` remind-me client (D286) speaks plain http to a loopback address only, over `rusty_http`'s sync TCP adapter, behind the client trait. An `https` URL, or http to a non-loopback host, is refused before any request with a clear error saying https is not built yet. Redirects are still not followed and the token rules in D286 stand. Supporting https means adding the first-party `crates/libs/net/rusty_tls` (rustls 0.23 and ring) to rusty_orch, running `rusty_http` over `rusty_tls::client::TlsStream`. That is a dependency change, on the ask-first list, and is Q76: it is asked with the step that runs lessons against the live remind-me, which D287 already keeps separate.

**Why.** D286 assumed `rusty_http` gave https; it is sans-IO plus a plain-TCP adapter, and nothing in rusty_orch's dependency tree does TLS (`millboard.rs` and `orch-openai` also refuse anything but plain http). Loopback-only needs no new dependency, nothing in this build talks to the live remind-me, and behind the trait https is a small later change. This narrows a `[default]` the expert set (D286), not a `[stated]` or `[agreed]` entry.

**Rejected.** Adding `rusty_tls` to rusty_orch in the lessons PR (a dependency change without Nano's yes; it also pulls rustls and ring into the orch binary). Allowing plain http to non-loopback hosts (sends the bearer token in clear, against the cloud capture hook's transport rule).

**Tag.** [default] · remind-me: mem_1333eb3592964a1499c5e31291969a40

**Key.** lel:1414:remind-me-client-transport

**Source.** let-em-loose-expert, 2026-11-30, answering the #1414 lessons build thread (branch `claude/project-thread-rg5d8s`); D286, D287; `LEL/SPEC.md` § Constraints (ask first: dependency or toolchain bumps); `crates/apps/rusty_orch/crates/rusty_orch/Cargo.toml` and `orch-openai/Cargo.toml` (depend on `rusty_http`, none on `rusty_tls`). Narrows D286's remind-me client bullet. Numbered D289 (first numbered D285). Renumbered 2026-11-30 from D282-D285 and Q73-Q74 (D286-D289, Q75-Q76): open PRs #2006 (D275-D277, D281, Q71-Q72), #2007 (D278-D280) and #2008 (D282) hold the numbers below; main ends at D274 and Q70 (checked 2026-11-30, dottiusmaximus source review, PR #2009 comment 7282937386). Amended 2026-11-30 by the same review: item 3 of the client below.

**Amendment (2026-11-30, [default]).** From the same dottiusmaximus source review (PR #2009 comment 7282937386; a review constraint, not a Nano decision). The transport rules above stand, and the client now classifies its errors for D286's amendment:
1. A refused URL (https, or http to a non-loopback host), a connect failure, or a socket-setup failure before any request byte is written is **unsent**. The row is marked `unsent` and is sent again on the next run, saved `pending` first.
2. Any error after the first request byte is written (write, read, timeout, a response that does not parse) is **possibly sent**: the row stays `pending` and is only looked up later, never resent.
3. The lookup confirms only a memory tagged with the exact `lesson:<T>:<I>:<N>:<trigger>` key; several matches are `failed`, fail closed. An `unsure`, `unsent` or `failed` lesson makes `rusty_orch lessons` exit 1.
*Why.* Only the client knows whether a request byte left; making that the unsent line keeps write-ahead protection and never retries after a possible send.

## D298. #1382 slice 4 splits: 4a gateway/token end-to-end in a test-only `crates/tools/lel_e2e` now; 4b jailed toy agent and egress after #1412

**Decision.** Slice 4 of `1382-token-slices.md` is built in two PRs. **4a (now):** a new test-only crate `crates/tools/lel_e2e` (`[package.metadata.rusty_mill] layer = "tools"`, like `crates/tools/lel_treegen`; `publish = false`; no library code) with `orch-token`, `agentgateway` and `rusty_orch` (orch's builder token path) as dev-dependencies, so neither side imports the other (D102). Its tests start the real gateway in-process with `jwtAuth` (a file JWKS built from `orch_token::jwk`, issuer `lel-orch@<host>` as `orch-token` sets it and 726-sandbox-design.md §2 fixes it, audiences `["lel-gateway"]`) and `lelPolicy` (a builder lens policy and `revoked`, D249) in front of a stdio mock MCP target, mint through orch's own `builder::token::mint_for` and token guard, and assert that an orch-minted token reaches its lens tools and no others, and that no token, a foreign key, an expired token, a stale policy digest, a gateway for another audience and a token revoked when its session ends are refused. It reuses agentgateway's `tests/common` helpers and `examples/mock_mcp_server.rs` by path (`#[path]`, `[[example]] path =`), not by copying. **4b (after #1412's egress, PR #2013, merges):** the same crate adds the toy agent in `lel-jail` with `net` and proves a direct connection to any other address fails (§9.4). 4b is the card's "Done when"; 4a does not close #1382.
**Why.** Sequencing inside the approved slice plan (D180, D209, D212): #1375 to #1379 are Done (card #1382 comment, 2026-11-28), so only #1412's egress is missing, and only the jail half needs it. 4a proves the D-b shared contract (orch mints, gateway checks) end to end, which no test does today: gateway tests hand-roll RS256 tokens and `orch-token` tests decode with `jsonwebtoken` only. The tools layer is forced by `.github/scripts/check_workspace_layers.py`, which refuses cross-family apps dependencies, dev-dependencies included. Both dependencies are workspace members, so no new package enters the lock file.
**Rejected.** Waiting for #2013 before any slice 4 work (leaves the contract untested for no reason). Stacking 4a on the unmerged #2013/#2012/#2008 drafts owned by another thread. Placing the crate under `crates/apps/rusty_orch/crates/` (fails the layer check). Copying the gateway's test helpers and mock server (drift).
**Tag.** [default] · remind-me: mem_392a4e05e4554d599dfb38557b40f6df
**Key.** lel:1382:e2e-slice4-split
**Source.** Let Em Loose expert, 2026-11-30, answering the #1382 build thread's slice 4 question; `1382-token-slices.md` §2 item 4; `726-sandbox-design.md` §2 (`iss` = `lel-orch@<host>`); `orch-token/src/lib.rs` (`issuer: format!("lel-orch@{host}")`). Slice 4 is security-sensitive and still gets independent review (slice plan §2). Numbered D298 because D290 to D297 are taken on open PRs (#2006, #2013, #2015).

## D299. #1456: the Survey lens is an optional `survey` config entry; when configured, `lens run` runs one Survey pass per task before the ordinary passes (amended by D302)

**Decision.** The lens config takes an optional top-level `"survey": {"id", "prompt", "providers", "max_claims", "collect"}`, like D99's `alien` entry, instead of a lens `kind` key (GOLDFISH-REVIEW M6). Its id is its own BBP role and may not be an ordinary lens's id. Its calls use read-only tools, so its providers must be CLI ones. A cloud provider reads only the filtered view. When the entry is configured, `lens run` runs one Survey pass on every task before the ordinary passes; there is no `--survey` flag. The pass always seeds the intent-line claims, and adds base-behaviour claims when the task's frozen profile set names a `baseline` (`bbp open --base`, D62) (D300, D302). It runs once per task, judged from BBP with no orch-store record: a rerun posts only for intent lines that have no survey claim yet, and base-behaviour claims only when the task has none. `collect` is the argv of the read-only test-listing command that the seed-task seal runs (D305), with a `{path}` placeholder for one test file or `tests/frozen`, for Rust a wrapper running `cargo test --test <target> -- --list` for the file's target. It prints one test id per line, and it is required when `survey` is present. It is distinct from the seed task's compile-only `build-tests` runner profile (clarified 2026-11-30 after PR #2006 review). Under D303 the pass runs in the seed task. A real task whose `baseline` is a sealed seed commit runs none, because its lines are covered there. Its calls go through the meter, the task ceilings and the breaker like any lens call.
**Why.** This is a layout choice inside the approved Survey kind (D62) and PLAN PR 2. A runner pass outside the scheduler follows D78/D99 and avoids a `lens_states` schema tag. Deriving "already surveyed" from BBP adds no store schema and is the most reversible option. Enabling by config, not a flag, matches D302's "runs on every task"; per-line resumption keeps a crashed pass from leaving intent lines unseeded for good.
**Rejected.** A lens `kind` key, which mixes Survey into the scheduler. An orch-store survey marker. A `--survey` flag that is off by default. Brownfield-only runs, as first drafted (D302 chose every task). Skipping the whole pass once any survey claim exists.
**Tag.** [default] · remind-me: mem_5f2c41d3b2f24b3fba3db6db3ef3a827
**Key.** lel:1456:survey-runner-pass
**Amended.** Providers: narrowed by D313 (intent-line call may be local; base call CLI only).
**Source.** let-em-loose-expert, 2026-11-30, for the #1456 design thread. D62, D78, D99, D138, 598-build/PLAN.md PR 2, GOLDFISH-REVIEW M6, `orch-lens/src/config.rs` LENS_KEYS. Amended the same day after Nano's D302.

## D300. #1456: Survey claims are ordinary `tests`-domain claims with no `answers`: one per intent line (uncapped) plus base-behaviour claims capped by `max_claims` (default 10); accepted like any claim (amended by D302)

**Decision.** Each Survey post is one claim with no `answers`. Survey posts no evidence. Origin is shown by the author role, with no new field. There are two sorts (D302):
1. **Intent-line claims, every task.** Exactly one per `always`/`never`/`example`/target line of the frozen intent, the line identity D178 uses (`600-builder-session-design.md` §3). `domains` are `tests` plus the line's domain, `reversible` is set per line, and `refs` name the brief and the line. They are not capped: the frozen, human-written intent already bounds them, and a cap would drop intent lines silently. A line the reply leaves out or doubles is logged, and the next run fills it (D299).
2. **Base-behaviour claims, only with a `baseline`.** Each states one observable behaviour of the base at the `baseline` commit. `domains` are `tests` plus the code-area domain, and `refs` hold the file refs (D149). They are capped by `max_claims` (default 10): a reply past it keeps the first ten and logs the rest.

So a task's Survey total is at most its intent lines plus `max_claims`. The claims are scored by the review lenses like any claim, and the author never reviews them (D34). Their characterisation tests arrive as builder candidates on those `tests` claims, under the protected-path exemption and the non-author support rule (addendum § Protected test paths; D37). Nano sees them only through the existing escalation rules.
**Why.** BBP's `answers` is optional (addendum Records), so no BBP change is needed. The `tests` claim path is the one PLAN PR 2 names. The intent bounds its own seed count; the base survey is open-ended, so a config cap bounds its spend.
**Rejected.** A new claim field or BBP schema bump. Survey writing test files itself (lenses post only claims and evidence). Special Nano acceptance for Survey claims. One shared cap of "intent lines + 10": same total, but a long reply of base claims could crowd out intent lines.
**Tag.** [default] · remind-me: mem_1873175c117746b3807f224e06f45819
**Key.** lel:1456:survey-claim-shape
**Source.** let-em-loose-expert, 2026-11-30, for the #1456 design thread. D34, D37, D149, D178, `600-builder-session-design.md` §3, `bbp-claims-addendum.md` Records and § Protected test paths, 598-build/PLAN.md PR 2. Amended the same day after Nano's D302.

## D301. #1456: the Intent lens is a CLI suggestion, `rusty_orch lens intent`, that prints a `bbp human intent` line and posts nothing

**Decision.** `rusty_orch lens intent --dir D --task T --draft FILE` reads the current brief, the draft brief at FILE and the task's claim lines, asks the configured Intent lens once, and prints a suggested `bbp human intent --brief FILE --claims … --domains …` line (comma-separated lists, PLAN B4). It posts nothing to BBP, the inbox or the board. Its prefix is raw, like D99. Its providers must clear the context class (the highest class of the claims shown), and its call goes through the task's meter and ceilings. Nano confirms `affects` by running or editing the printed command, which keeps `intent_revised` a human operation (D59).
**Why.** S11 in the adopted PLAN v1: a suggestion is neither a claim nor evidence, so it has no BBP channel. Printing only is the most reversible option.
**Rejected.** Posting the suggestion to BBP. Showing it in the Mill Board inbox (new board API, ask-first; Q71). Applying `affects` automatically.
**Tag.** [default] · remind-me: mem_4696886f11b647cfb4592780c065ee6f
**Key.** lel:1456:intent-cli-suggestion
**Source.** let-em-loose-expert, 2026-11-30, for the #1456 design thread. D59, D62, D86, D99, 598-build/PLAN.md PR 3 and v1 S11, GOLDFISH-REVIEW S11.

## D302. #1456: Survey seeds both: one claim per intent line on every task, plus base-behaviour claims when a baseline exists

**Decision.** Nano chose option a) for the greenfield-seed question: the Survey lens runs on every task. It posts one claim per intent line, plus base-behaviour claims when a `baseline` exists. Survey therefore carries the seed step of the approved #600 design (D66, `600-builder-session-design.md` §3), so no third lens is added. The Intent lens stays a CLI suggestion that posts nothing (D301). This amends D299 (the trigger becomes every task) and D300 (the intent-line claim sort). His words do not settle how the `suite:*` tests, which #600 §2 freezes at open, come from claims posted after open; that is Q72. The #1456 design as a whole still needs his approval (D25).
**Why.** It keeps D66's approved seed step without a third lens, using the existing `tests` claim path (the card's recommendation reason).
**Rejected.** b) Survey brownfield only, as the card first said, with #600's intent-line seed and `suite:*` moved to a new card. c) The Intent lens gains a posting role and seeds greenfield, while Survey stays brownfield.
**Tag.** [stated] · remind-me: mem_39d4a1c420394445a2df129e839bb0f3
**Key.** lel:1456:survey-seeds-both
**Source.** Nano tapped option A "Survey seeds both" ("Survey runs on every task: one claim per intent line, plus base-behaviour claims when a baseline exists.") on decision card `cmsg_014AqbZs58L565hMV2pFkCX57Vz2HgaiYQFrsu8mNVEAh5` ("Which lens seeds greenfield intent-line claims for #600?"), in the thread "Design Survey and Intent lenses" `cmsg_014AqbZs58L565hMV2pFkCX5Fd5UVGzwSvVGEZFFjNVDrs`. The platform's tap record `cmsg_014AqbZs58L565hMV2pFkCX5WXtJCFqP8XJgPUuwmwDPWX` shows it was chosen by `user_017VLiNhKozoDrKfnzzxWqhg`, Nano's account (as in D251), at 2026-11-30T15:03:46Z. Read by the expert. Amends D299 and D300; relates to D66, D301. Numbered at merge (`lel_decisions.py stamp`, #2011).

## D303. #1456 / Q72: red greenfield seed tests are written and accepted in a separate seed task before the real one; `--base` skips those profiles

**Decision.** Nano chose option a) on how red greenfield seed tests reach the frozen suite. The tests are written and accepted in a seed task opened before the real task. They then sit in the real task's `baseline`, so they are frozen at open, as #600 §2 (D66) says, and §2 needs no amendment. D30 (Failing runs block) is unchanged. The real task's `bbp open --base` must skip the profiles that run those tests, because they are red until the feature exists. That exclusion is accepted in principle. Its exact CLI and baseline-report shape is a host public API change, and it still needs his approval with the #1456 design (D25). How the seal proves tests were collected (orch-run collection or a report count) stays open in Q72.
**Why.** It keeps D30 and #600's frozen-at-open rule intact; only the `--base` check needs a narrow exclusion (the card's recommendation reason).
**Rejected.** b) An addendum change so that a tests-only candidate is not blocked by failures in files it adds. That would partly reverse D30 and change a BBP rule.
**Tag.** [stated] · remind-me: mem_34fc485ec5f442da89b80beb4c02d0c1
**Key.** lel:1456:seed-task-for-red-tests
**Source.** Nano tapped option A "Separate seed task" ("Seed tests are written and accepted in a task before the real one, so they are frozen at open as #600 says; --base must skip those profiles.") on decision card `cmsg_014AqbZs58L565hMV2pFkCX5LCJH8EVSipkxAzX8aHvraR` ("How should red greenfield seed tests get into the frozen suite (Q72)?"), in the thread "Design Survey and Intent lenses" `cmsg_014AqbZs58L565hMV2pFkCX5Fd5UVGzwSvVGEZFFjNVDrs`. The platform's tap record `cmsg_014AqbZs58L565hMV2pFkCX58aZFP9EVaoGeHtLtiFmxFh` shows it was chosen by `user_017VLiNhKozoDrKfnzzxWqhg`, Nano's account (as in D251 and D302), at 2026-11-30T15:44:46Z. Read by the expert. Answers part of Q72; relates to D30, D66, D86, D302. Numbered at merge (`lel_decisions.py stamp`, #2011).

## D304. #1456: the Survey and Intent lens design is approved as written, including a seed task for every real task, `bbp open --baseline-skip` and `rusty_orch lens seal`

**Decision.** Nano approved `1456-survey-intent-lenses-design.md` (PR #2006) as written. This satisfies D25, and the build may start in its slices. The approval covers:
1. Reading D302: every real task gets a seed task first (D303). Survey runs in the seed task, and the real task runs no Survey pass.
2. A host public API change: `bbp open --base REF --baseline-skip <profiles>`. It may skip only seed-test profiles whose paths are protected test paths. The baseline report lists the skipped profiles, so they fall under `baseline_digest`. Build profiles and `suite:base` must still pass.
3. A new command, `rusty_orch lens seal`. It re-runs the seal check, writes one commit (`baseline` plus the manifest's diffs) on `seed/<task>` in the experiment repo, checks the commit against the sealed manifest, and prints its id.
4. The defaults D299 to D301 as amended, and the `lens intent` surface.

Review and merge rules, paid-run gates (D134) and deployment authorisation are unchanged.
**Why.** No BBP schema change. Intent only prints a suggestion. Survey's claims are reviewed like any claim. The two commands are the smallest way to build the seed task Nano chose.
**Rejected.** None put to him beyond D302's and D303's alternatives.
**Tag.** [stated] · remind-me: mem_413b208364134376b7eaf8e900eb3484
**Key.** lel:1456:design-approved
**Source.** Nano, thread "Design Survey and Intent lenses" `cmsg_014AqbZs58L565hMV2pFkCX5Fd5UVGzwSvVGEZFFjNVDrs`: he asked "what do you recommend" (`cmsg_014AqbZs58L565hMV2pFkCX5G7GPSLH44PyqCNUz8uGK8h`, 2026-11-30T17:41:23Z). The coordinator recommended approving all three: the whole design, including every real task getting a seed task; both commands; and Q72 option a (`cmsg_014AqbZs58L565hMV2pFkCX5JdTp3p4Aijty2hbj31h1ef`). Nano replied "Concur" (`cmsg_014AqbZs58L565hMV2pFkCX56JGkVk9DeAGqyCkpTiWUQ4`, 2026-11-30T17:41:32Z, author `user_017VLiNhKozoDrKfnzzxWqhg`). Read by the expert. PR #2006 comment 7286713614 (login `baileyrd`, 2026-11-30T17:42:11Z) carries the matching text "Approved: the #1456 design as written, including bbp open --baseline-skip, rusty_orch lens seal, and every real task getting a seed task. Q72: orch-run collection (option a)."; under the shared login it is a pointer only, and the thread message is the proof. Numbered at merge (`lel_decisions.py stamp`, #2011).

## D305. #1456 / Q72: the seal proves collected tests by orch running `survey.collect` itself

**Decision.** The seed-task seal proves that each accepted Survey claim has at least one collected test. orch runs the `survey.collect` command itself (D299), read-only and sandboxed on the seal tree, as it runs alien probes (D96). The listing must show at least one test from each accepted claim's files. Ids are bound to claims by file, through each candidate's own diffs; the mechanism and its fail-closed cases are in `1456-survey-intent-lenses-design.md` § Seed task, step 3.4 (clarified after PR #2006 review; the decision is unchanged). No BBP schema change. Accepted trade-off: the runner does not vouch for the listing. A `collected` count in the runner's `ProfileResult` may be added later if that matters. Closes Q72.
**Why.** `ProfileResult` holds only `name`, `exit_code` and `failed`, so a runner report cannot tell a zero-test run from a pass. orch is the gatekeeper, and this needs no schema change.
**Rejected.** b) A `collected` count in the runner's report (BBP schema change), for now.
**Tag.** [stated] · remind-me: mem_6628b386ecfc441896272edcd8e4db2e
**Key.** lel:1456:q72-orch-run-collection
**Source.** Same exchange as D304, item 3 of the recommendation. Nano, thread "Design Survey and Intent lenses" `cmsg_014AqbZs58L565hMV2pFkCX5Fd5UVGzwSvVGEZFFjNVDrs`: he asked "what do you recommend" (`cmsg_014AqbZs58L565hMV2pFkCX5G7GPSLH44PyqCNUz8uGK8h`, 2026-11-30T17:41:23Z). The coordinator recommended approving all three: the whole design, including every real task getting a seed task; both commands; and Q72 option a (`cmsg_014AqbZs58L565hMV2pFkCX5JdTp3p4Aijty2hbj31h1ef`). Nano replied "Concur" (`cmsg_014AqbZs58L565hMV2pFkCX56JGkVk9DeAGqyCkpTiWUQ4`, 2026-11-30T17:41:32Z, author `user_017VLiNhKozoDrKfnzzxWqhg`). Read by the expert. PR #2006 comment 7286713614 (login `baileyrd`, 2026-11-30T17:42:11Z) carries the matching text "Approved: the #1456 design as written, including bbp open --baseline-skip, rusty_orch lens seal, and every real task getting a seed task. Q72: orch-run collection (option a)."; under the shared login it is a pointer only, and the thread message is the proof. Numbered at merge (`lel_decisions.py stamp`, #2011).

## D306. #1456: a re-seed inherits evidence for unchanged intent lines from an authenticated parent seal; changed and removed lines' tests go to Nano through `base_test_changed`

**Decision.** This is the re-seed after an intent revision, inside D304's approved seed-task design.
1. **Parent.** The new seed task opens on the old seed commit. `lens seal` writes the seed task id as a commit trailer. orch authenticates the parent by recomputing its seal from that task's BBP log and requiring its manifest to equal the new `baseline`'s protected tree. With no match there is no parent, and every line needs fresh evidence.
2. **Lines,** compared by their canonical record `(section, D178 id, text)`, the section being the brief heading (`always`, `never`, `example`, `target`). The section sits beside the D178 id, so D178 references are unchanged. A line whose section or text changed is a changed line and inherits nothing:
   - An unchanged line inherits the parent's evidence triples if every `(file, id)` is still in the new full listing. Survey posts no claim for it, which refines D300's "one per line" for a re-seed.
   - Added and changed lines get fresh claims with at least one new id. A changed line's candidate must delete or rewrite the old text's tests.
   - A removed line gets one retirement claim, whose candidate deletes its tests.
   - The parent's accepted base-behaviour claims are inherited the same way, by claim id and text, if every `(file, id)` is still listed; their tests are not orphans, and Survey posts no new base-behaviour claims on that re-seed. Dropping one takes a `reversible: false` retirement claim; an inherited id gone without one fails the seal.
3. **Nano's gate.** Changing or deleting tests at the seed task's base is refused `base_test_changed` unless the claim is `reversible: false` (D86). So changed-line and retirement claims are posted `reversible: false`, and C-R6 sends them to Nano.
4. **Orphans.** A full-listing id that a seal in the chain added and that is now evidence for no current line or accepted or inherited base-behaviour claim is an orphan and blocks the seal. Ids under `tests/frozen/**` at the first seed task's `baseline` are recorded as `pre_existing`, inherited by re-seeds, need no claim, and must stay listed.
**Why.** Without inheritance, a re-seed could not meet step 3.4's new-id rule for unchanged lines, and the tests of changed or removed lines would stay in the suite. The recompute needs no stored state or schema, and `base_test_changed` already routes test removal to Nano.
**Rejected.** Re-claiming every line on a re-seed, which fails the new-id rule. Trusting the commit trailer alone, which anyone with repo write could forge. Deleting old tests without Nano.
**Tag.** [default] · remind-me: mem_261140d69ff04f8eb756be9e0d882dea
**Key.** lel:1456:reseed-inheritance
**Source.** let-em-loose-expert, 2026-11-30, for the #1456 thread, answering Codex's P2 finding on PR #2006 head 1f763e2be. D86, D178, D300, D303, D304, D305, addendum C-R6. Numbered at merge (`lel_decisions.py stamp`, #2011). Amended 2026-11-30 after the PR #2006 source review (comment 7289381871): lines and the admission fallback compare section as well as id and text. Amended again after Codex finding 4744437084: accepted base-behaviour evidence is inherited too.

## D307. #596 value score weights for stakes and reversibility

**Decision.** In the #596 value score, stakes weigh Low 1, Medium 2, High 4, and reversibility weighs reversible 1, irreversible 2, as named constants in orch-lens. They may change during Phase A (shadow) and are frozen before the Phase B paired runs.
**Why.** Card #596 names the terms but not their weights. Reusing D29's stakes scaling (budgets 8/16/32, doubled if irreversible) keeps one stakes ratio across budget and score. Freezing before Phase B keeps D36's rule pre-registered.
**Rejected.** Low 1 / Medium 2 / High 3 (a second, unrelated stakes ratio).
**Tag.** [default] · remind-me: mem_96addcd8e867479aa45ade161c9584bd
**Key.** lel:596:value-weights
**Source.** Card #596 design v0 comment (2026-11-02), now `596-value-scheduling-design.md`; D29; D36. First recorded 2026-11-04 on the #596 slice-1 branch (`claude/project-thread-cqdt2f`, closed PR #1484), which never reached main; restored 2026-11-30 when #596 was unparked, under the same number, which main had left unused.

## D308. #596 cost counts pending runs from orch's in-flight jobs

**Decision.** The score's cost is 1 + the claim's in-flight jobs in orch's scheduler state (`State.in_flight` entries for that claim) + 3 if nothing is built yet (the claim has no current candidate: `orch_lens::card::Card::current` is `None`, which orch-lens already copies from `ClaimView::current`; no new field). The "pending runs" term is kept and read from orch, not from BBP. A question (`orch_lens::schedule::is_question`: domain `question`, no `answers`) never pays the +3: no candidate ever names a question, so it would always count as unbuilt and its proposal jobs, which create the candidates, would rank below built claims. The in-flight term is 0 while `round` runs jobs one at a time; it starts counting once jobs run concurrently. (Amended 2026-11-04 after a fresh-context review; reworded 2026-11-30 for the `Card::current` field on main.)
**Why.** `ClaimView` has no pending-run count and D36 forbids a BBP change, but orch already knows what it has in flight on each claim, which is what the term guards against: piling effort onto a claim already being checked.
**Rejected.** Dropping the term until BBP exposes it (changes the approved formula). Adding a count to `ClaimView` (BBP change, against D36).
**Tag.** [default] · remind-me: mem_56219e7c93dc40749a9a7d5b1176bcc4
**Key.** lel:596:pending-runs-cost
**Source.** Card #596 design v0 comment (2026-11-02), now `596-value-scheduling-design.md`; D36; `crates/apps/rusty_orch/crates/orch-lens/src/schedule.rs` (`State.in_flight`, `is_question`); `crates/apps/rusty_orch/crates/orch-lens/src/card.rs` (`Card::current`). First recorded 2026-11-04 on the closed PR #1484 branch; restored 2026-11-30.

## D309. #596 schema and API items are approved

**Decision.** Nano approved the #596 design's "Needs approval" list: the orch-lens `Policy` trait and its config; orch-store question and shadow records; the `--policy` and `--shadow` flags and `rusty_orch lens shadow`; the experiment intents and holdouts in Factory. The exact orch-store record shapes are those in the design. The design file was lost from project files and is rebuilt in the repo from card #596's comments; the slice that adds the records checks its shapes against this list and the rebuilt design.
**Why.** Design first on every card (D25); clears the ask-first schema/API gate for the #596 build. It authorises no paid run (D38, D134).
**Rejected.** None recorded.
**Tag.** [stated] · remind-me: mem_f4df31cb57b840bc8f88e140b13ba3cc
**Key.** lel:596:schema-api-approved
**Source.** Card #596 comments recording Nano's review: the status comment of 2026-11-02 20:40Z ("Design and Phase B intents are approved") and the Phase B approved-edits comment (2026-11-02); the approved list is in the card's design v0 comment (2026-11-02). Pointer: mem_f4df31cb57b840bc8f88e140b13ba3cc ("Approved APIs: Policy trait, orch-store question+shadow records, --policy/--shadow, rusty_orch lens shadow, intents+holdouts in Factory"). Rebuilt in the repo (D94) as `596-value-scheduling-design.md` and `596-phase-b-intents.md` from those three comments plus D36, D38 and D57. First recorded 2026-11-04 on the closed PR #1484 branch; restored 2026-11-30.

## D310. #596 value-driven scheduling unparked; work resumes on the approved design

**Decision.** #596 is unparked, ending Nano's parking of 2026-11-04 ("park this"; remind-me mem_ca68359314634c01b1b6d1f2f07b2263). Work resumes on the approved design (D36, D38, D57, D309): slice 1 (value score and `Policy` seam) is ported from the closed PR #1484 onto main as PR #2022, then the shell flags and records, then "the board asks"; fork-and-collapse waits for #1318. Unparking approves no new design and no spend: a deviation from the approved design goes back to Nano (D25), and Phase B paid runs need his fresh OK (D38 as corrected, D134). The card's `parked` tag is stale until the board is updated.
**Why.** The coordinator listed #596 as held because it was parked and asked whether to start it anyway; Nano answered "start all three".
**Rejected.** Keeping #596 parked.
**Tag.** [stated] · remind-me: mem_ea35988808894d08b1059f4512a93307
**Key.** lel:596:unparked
**Source.** Coordinator project-chat post `cmsg_014AqbZs58L565hMV2pFkCX5KgFF2mcK5dSVbjbcj4HUtp` (2026-11-30T19:06:47Z, agent): "#596 is tagged parked, from your earlier parking. #1397 is tagged needs-nano. #1354 is a migration, and my notes say to ask you first. Tell me if you want any of the last three started anyway." Nano's next project-chat message `cmsg_014AqbZs58L565hMV2pFkCX5LbvH2fUgJGR6F9zdXzqDGg` (2026-11-30T19:09:37Z, author Nano): "start all three". It is a separate message, not a threaded reply, so the link is adjacency; the expert read both bodies. #1397 and #1354 are not Let Em Loose decisions and are not recorded here.

## D311. #1456: Survey intent-line ids, line refs and reply shape

**Decision.** Build detail inside D299, D300 and D304, for slices 1-2.
1. **Lines.** The intent lines are each list item under `always`, `never` and `examples` (`example` is the same section; an intent with both keys is refused), and each `key: value` entry under `targets`. These fail closed, quoting the line: a recognised key with an inline value after the colon; any other line shape inside those blocks; and the same normalized text in two different sections. The same text twice in one section is one line, and it is logged. A line's D178 id is its text as `untested::normal` gives it, and D178's own uses (the untested map) keep it. Survey's coverage key is (section, text), and the seal records each line's section. A section move is a new coverage key, so a re-seed (D306) treats it as one line removed and one added, and evidence never crosses sections.
2. **Line refs.** The prompt numbers the lines, and the reply names each line by number. The shell posts the claim with refs = [`art:<current brief>#line/<sha256 hex of "<section>/<text>">`]; BBP fragments are opaque, at most 128 characters. The claim's text is only the behaviour. A line is covered for the once-per-task check if any claim by the survey role refs a brief artifact with that fragment, in any state.
3. **Domains.** The model gives one domain per claim, checked by the BBP domain rule. The shell adds `tests` and removes duplicates. Base-behaviour claims work the same way.
4. **Reply.** The reply is `{"lines": [{"line": N, "text", "domain", "stakes", "reversible"}], "base": [{"text", "domain", "files": [paths], "stakes", "reversible"}]}`, parsed by `orch-lens::survey`, not `post.rs`. A base claim's refs are the brief artifact plus `art:<brief>#base/<path>` for each of its 1 to 4 files. Each file must exist at `baseline`, and a fragment over 128 characters is dropped. A claim left with no valid file is dropped and logged.
5. **Stakes and reversible** are the model's choice per claim, validated as in `post.rs`. D306's changed-line and retirement claims are always `reversible: false`.
**Why.** BBP refs name only artifacts and messages, but an artifact ref takes an opaque fragment. A hashed line id in a ref built by the shell lets the once-per-task check run from BBP alone, with no schema change. A line number is less brittle than asking the model to echo the text. D178's text identity is what the existing code uses.
**Rejected.** A text marker such as `intent: <line> ::`, which uses up the 500-character limit and depends on the model copying the text exactly. Text-only coverage keys, which let evidence cross a section move (PR #2023 review). Reusing `post.rs` with MAX_POSTS 6. Naming base files only in the text.
**Tag.** [default] · remind-me: mem_690c1e838792425a8b2778413659b007
**Key.** lel:1456:survey-line-ids-and-reply
**Source.** let-em-loose-expert, 2026-11-30, #1456 build questions 1-5. D178, D299, D300, D306; `untested.rs`, `post.rs`, `rusty_bbp/src/record.rs` (`Ref::Art` fragment); `bbp-v0.5-implementation-spec.md` R4. The design's "(D149)" for file refs is a mis-citation. Amended 2026-11-30 after PR #2023 review comment 7289381369.

## D312. #1456: the Intent lens config entry

**Decision.** The lens config takes an optional top-level `"intent": {"id", "prompt", "providers"}`, shaped like D99's `alien` entry. Its id must differ from every ordinary lens id and from the survey and alien ids. It uses no tools, so any provider kind is allowed; each call still checks provider classes against the highest class of the claims shown (D301). `lens intent` refuses with a clear error when the entry is absent.
**Amended.** 2026-11-30 (PR #2026): "any provider kind is allowed" now reads: every provider in `intent.providers` must have an adapter that can enforce a tool-less call (the capability in D329), and config load refuses any other, naming it. It is refused rather than skipped, as Survey does, because the Intent lens has no tool-using call to keep such a provider for.
**Clarified.** 2026-11-30 (PR #2026, Codex P2): `lens intent` reads through the intent role's own `bbp mcp` session, so the role filter and taints apply (D98, D138). Its `read` and `get_artifact` calls are charged to the task under R11 like any lens read, even when the provider call then fails. "Posts nothing" (D301) means no claim, evidence or other message, not no log events. A non-mutating replay read such as `bbp claims` was rejected because it has no role filter.
**Why.** D301 names "the configured Intent lens" but gives no shape. Reusing alien's shape is the smallest change and the easiest to reverse.
**Rejected.** A lens `kind` key. Reusing the survey entry.
**Tag.** [default] · remind-me: mem_cb2fede3499e469aa947f35b5c7d6a13
**Key.** lel:1456:intent-lens-config
**Source.** let-em-loose-expert, 2026-11-30, #1456 build question 7. D99, D301, orch-lens `config.rs`.

## D313. #1456: Survey's intent-line call may use local providers; the base-behaviour call stays CLI only (narrows D299)

**Decision.** Nano chose option b) on which providers Survey may use. The Survey pass makes two calls:
1. **Intent-line call.** It reads only the frozen brief and uses no tools. It may use every provider in `survey.providers` that is cleared for the context class, local `openai-http` ones included, in list order.
2. **Base-behaviour call** (only with a `baseline`). It reads the base tree with read-only tools, so it uses only the CLI providers in the list. If there is a `baseline` and the list has no CLI provider, the base call is skipped and logged. The task then has no base claims, so a later run with a CLI provider posts them (D299's once-per-task rule). Config load accepts any provider kind in `survey.providers`, because a config with only local providers is valid when there is no baseline.
This narrows D299's rule that Survey's providers must be CLI ones (approved with the design in D304). Nothing else in D299 changes. Each CLI (cloud) call still needs Nano's yes under D134.
**Why.** It matches the design's "Default providers are local" and D134's limit on paid calls. CLI providers are needed only where tools are used (the option's reason on the card).
**Rejected.** a) CLI only, as D299 said, which would make every Survey pass a cloud call waiting on a paid-call yes.
**Tag.** [stated] · remind-me: mem_be8406f450d64ef598b6f515088182ca
**Key.** lel:1456:survey-provider-split
**Source.** Nano tapped option B "Split: brief-only call may be local" ("The intent-line call (brief only) may use local models; the base-behaviour call with read-only tools stays CLI only.") on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4PX7tEY166Qv2t1k7129U3u` ("Which providers may the Survey lens use for intent-line seeding?"), in the thread "Build Survey and Intent lenses" `cmsg_01WgyiM31RsSnZTgNuPX2VE4RyXjKQkHs2kZdQ7p5P8Lnt`. The platform's tap record `cmsg_01WgyiM31RsSnZTgNuPX2VE4GM8xyox4zXHERSmPVNvhV5` shows it was chosen by `user_017VLiNhKozoDrKfnzzxWqhg`, Nano's account (as in D302 and D303), at 2026-11-30T19:15:16Z. Read by the expert. Narrows D299; relates to D134, D304, D311.

## D321. #1412 S2+S4: gateway-only egress for jails, with the gateway holding Nano's Claude login; ends D166's exception

**Decision.** Nano chose "Yes, as designed" on the #1412 card "Allow gateway-only egress for jails, with the gateway holding your Claude login?". Its consequence: "New jail.json net field, the gateway holds the login, plus one live-token spike to prove subscription OAuth works through the proxy." So 726-sandbox-design.md §9.4 and §9.5 go ahead: the jail's network namespace has loopback only and a host-side forwarder reaches only the gateway; model traffic goes through the gateway's LLM pillar (`agentgateway-llm`) with the CLI's base URL pointed at it; the gateway holds the provider login, and D166's read-only `~/.claude` root goes away when the model route lands, as D166 says it must (D101 back in force). This settles the §11 public-API item for the `net` field and the §11 credentials item in principle (the gateway holds and forwards the login). It approves one live-token spike, run by Nano, before the model route is relied on. It does not approve gateway deployment, other host writes on BaileyAi, or the `mounts` field; those stay ask-first (§11). CI, review by `dottiusmaximus` and the merge rules still apply.
**Why.** It is the approved design (§9.4, §9.5); the spike is its only live-token step and settles the §9.5 risk.
**Rejected.** Keeping D166's read-only `~/.claude` and letting the forwarder also reach api.anthropic.com (departs from the design); deferring network isolation (jails keep internet egress).
**Tag.** [stated] · remind-me: mem_763dd8f99cd74187b6a3acd4c471aeee
**Key.** lel:1412:gateway-only-egress-provider-login
**Source.** Nano, tap on option 0 "Yes, as designed", decision card `cmsg_014AqbZs58L565hMV2pFkCX55cYcF9R2m6TcpcABNfD4wN` in the #1412 thread `cmsg_014AqbZs58L565hMV2pFkCX57R3gYoTVeeXhtbHkCNdLh1`; tap record `cmsg_014AqbZs58L565hMV2pFkCX5SGZMkQre6diNgJJsCsVEv2`, 2026-11-30T15:45:20Z, `chosen_by` Nano's user id (the same id as his "Start on 1412", `cmsg_014AqbZs58L565hMV2pFkCX5GxAGorPxsTUFcwKoPWJLTr`). Ends D166; follows D101, D107, D290; 726-sandbox-design.md §9.4, §9.5, §11. Pending id, numbered at merge (#2011).

## D322. #1412 S2: `net` is `{gateway, listen}`; a pre-namespace forwarder process gets the init's in-namespace listener; `net` stays optional and unwritten by orch until S4

**Decision.** Implementation of D321's network half, shipped before the model route (S4):
1. **Field.** `jail.json` gains `"net": {"gateway": "<ip>:<port>", "listen": <port>}`, `deny_unknown_fields`. `gateway` is a literal socket address (IPv4 or IPv6), never a hostname, so the forwarder has exactly one destination and does no DNS. `listen` is 1–65535. No value of `net` selects internet egress.
2. **Namespace.** With `net`, `lel-jail` also unshares a network namespace inside the S1 user namespace and brings up `lo`; nothing else is configured. Any failure fails closed (exit 125, as D107 and D290).
3. **Forwarder (as built, amended 2026-11-30).** Before entering any namespace, `lel-jail` forks a dedicated forwarder process. It keeps the host's network, mount and user namespaces, closes every fd from 3 up except its socketpair end, ignores the group signals (D323), sets `PR_SET_PDEATHSIG` to SIGKILL and checks `getppid` against the launcher. The init (D323) unshares NET, brings up `lo` (new `rusty_libc::socket::set_interface_up`), binds and listens on `127.0.0.1:<listen>`, sends the listening fd to the forwarder over the socketpair (`SCM_RIGHTS`, byte `L`) and closes its own copy, so the agent never holds it. The init then waits up to 10 s (`HANDOFF`) for a one-byte `A` acknowledgment, which the forwarder (`take_listener`) sends only after it has received exactly one descriptor with byte `L` and wrapped it as its own `TcpListener`. EOF, a wrong byte or a timeout fails `net::enter`, which takes the launch-failure path (exit 125, D107), so the listener handoff is confirmed before the agent is forked. The acknowledgment does not show that the gateway is reachable or that the forwarder stays up. The forwarder accepts on that fd (a socket keeps the namespace it was made in) and runs one thread per connection, connecting only to `gateway` and copying bytes both ways. No TLS termination, no parsing, no new dependency, no `setns` (joining a network namespace needs `CAP_SYS_ADMIN` in the caller's own user namespace, which an unprivileged launcher lacks). Verified as root in the test (a request through the forwarder gets `pong`; from inside, the gateway's own address is refused and 192.0.2.1 is unreachable) and by hand as an unprivileged user. The handoff has unit tests over a `UnixStream` pair: success, peer gone, closes without answering, wrong answer, silent (timeout), and a forwarder that gets no descriptor and doesn't answer.
4. **Why a separate process.** The first answer had the launcher (host-side parent) serve the listener. A process that has unshared a PID namespace can't create threads (`clone(CLONE_THREAD)` returns EINVAL), so the launcher can't run a threaded forwarder; a process forked before any unshare can.
5. **Until S4.** Absent `net` keeps v0 egress (`Sockets::InternetOnly`, D107) and orch's `jail_file` does not write `net`, because the jailed CLI has no model route yet. S2 is tested with a local echo "gateway" only.
6. **At S4.** The model route lands, orch writes `net`, D166's `~/.claude` root is removed, and absent `net` then means a loopback-only namespace with no forwarder, never internet (§9.4: no file value brings back `InternetOnly`).
7. **Spike.** A paste-ready prompt for Nano to run on BaileyAi (the Claude CLI with `ANTHROPIC_BASE_URL` pointed at a loopback-only `agentgateway-llm` instance holding his login), in `docs/projects/let-em-loose/1412-gateway-oauth-spike.md`, committed in the S2 PR (D94). It says where the login is stored and how it is removed afterwards, and has Nano paste back a pass/fail. The result is recorded here before S4 relies on it.
This amends D290 item 8: the network namespace, forwarder and `net` ship before the model route, as two PRs, because `net` is unused until S4.
**Why.** All of it sits inside the design Nano approved (D321, §9.4). Passing the listener fd is the only way an unprivileged process outside the namespace can serve the jail's loopback, and only a process forked before the PID unshare can use threads. Keeping `net` optional and unwritten until S4 keeps the builder CLI working, and after S4 an absent field is stricter, not looser (D107).
**Rejected.** The launcher serving the listener itself (no threads after a PID unshare); the parent joining the jail's namespace with `setns` (needs host `CAP_SYS_ADMIN`); slirp or pasta (§9.4: no new dependency); a hostname in `gateway` (DNS indirection); making `net` required in S2 (breaks the builder CLI before S4); an `"internet"` value for `net` (would let the file weaken the jail).
**Tag.** [default] · remind-me: mem_351ec6e61aad41daa69fed2d200d1025
**Key.** lel:1412:s2-net-field-and-forwarder
**Source.** let-em-loose-expert, answering the #1412 S2 builder's questions, 2026-11-30; items 3–4 amended from the as-built S2 commit on branch `lel-1412-pidns` (forwarder process, EINVAL from `clone(CLONE_THREAD)` after the PID unshare); item 3's handoff acknowledgment from the as-built fix in `orch-jail` `net.rs` on branch `claude/lel-1412-egress`, prompted by review comment 7316073644 on PR #2013 and worded per 7316382547 (shared `baileyrd` login: a pointer only, not attributed to Nano); spike prompt `docs/projects/let-em-loose/1412-gateway-oauth-spike.md`, committed with S2; D321; 726-sandbox-design.md §9.4, §9.5, §11; D94, D107, D166, D290; `orch-jail` `spec.rs` (`Sockets::InternetOnly`, `deny_unknown_fields`).

## D323. #1412: the agent gets its own PID namespace under a reaping init; the mux's group signals reach only the agent, and the launcher passes the pty hang-up on

**Decision.** As merged (PR #2012, merge 23f3d4429; first built as 23be7bb84), superseding D290 item 2 ("no PID namespace yet"):
1. The launcher unshares PID together with the other namespaces, then forks the init (PID 1). The init forks the agent (PID 2), reaps orphans, and exits with the agent's status. The launcher mirrors it: the exit code, or 128 plus the signal number.
2. The mux signals the block's whole process group (C76, `rusty_mux` `pty/linux.rs` `kill_tree`), so those signals must act only on the agent and orch's `term` keeps its grace period. The init ignores SIGHUP, SIGINT, SIGQUIT, SIGTERM and SIGTSTP. The launcher ignores SIGINT, SIGQUIT, SIGTERM and SIGTSTP, but blocks SIGHUP and SIGCHLD and reads them from a signalfd made before the init is forked: an ignored SIGHUP would be discarded and the pty hang-up lost. The agent resets them to default before exec.
3. A pty master close sends SIGHUP to the session leader only, now the launcher. The launcher passes a kernel-sent SIGHUP (`si_code` SI_KERNEL) on to its group with `kill(0, SIGHUP)`, but only after the agent has exec'd: the agent holds a CLOEXEC socketpair end whose close signals readiness, so a hang-up during startup is held, not lost.
4. The init has `PR_SET_PDEATHSIG` set to SIGKILL, backed by a socketpair EOF check for a launcher that died before it was set (`getppid` reads 0 across the PID namespace), so it and the namespace die with the launcher.
5. Fail closed (D107): no signalfd, and the launch fails before anything starts; if watching breaks later, the launcher SIGKILLs the init (ending the namespace), reaps it and exits 125.
6. Tests on main: e2e `a_group_signal_reaches_the_agent_and_its_status_comes_back` (group SIGTERM, exit 143), `the_agents_status_comes_back_and_its_orphans_end_with_it`, `a_killed_launcher_takes_the_jail_with_it`, `a_terminal_hang_up_reaches_the_agent`, `a_hang_up_during_startup_still_reaches_the_agent`; unit `a_launcher_that_loses_its_signal_watch_ends_the_jail`.
**Why.** D290 held the PID namespace back until there was an init that reaps and keeps a pty signal from killing the launcher; this is that init. Ignoring the group signals, rather than forwarding them, keeps one delivery to the agent, since the mux already signals the whole group. The hang-up is the exception: the kernel sends it to the session leader alone, so the launcher must catch it and pass it on.
**Rejected.** A PID namespace without an init (no reaping; signals kill the launcher); forwarding group signals from the launcher (they would arrive twice); ignoring SIGHUP in the launcher, as first built (loses the pty hang-up); passing a hang-up on before the agent execs (it can arrive before the agent can act on it).
**Tag.** [default] · remind-me: mem_7c0ff83793b145bca1d125c059a7d1d6
**Key.** lel:1412:pid-namespace-reaping-init
**Source.** The #1412 builder's as-built report via the coordinator, 2026-11-30 (commit 23be7bb84); amended to PR #2012 as merged 2026-11-30 (merge 23f3d4429; `orch-jail` `src/init.rs`, `tests/jail.rs` on main), including the fail-closed fix 3ae07b059 for review comment 7291981901 on #2012 (`baileyrd` login; pointer only, not attributed); supersedes D290 item 2; D107 (exit and fail-closed contract), contract C76; `rusty_mux` `pty/linux.rs` `kill_tree`. Pending id, numbered at merge (#2011).

## D351. lel-jail binds five standard char devices; orch gives each builder a private TMPDIR; the free pass checks a login shell

**Decision.** Implementation default inside the approved #600 and #726 designs, from finding 1 of the D320 rerun (`1318-toy-run.md` § Result):
1. **lel-jail.** The minimal root (D290 item 4) always binds the host's `/dev/null`, `/dev/zero` and `/dev/full` (read and write) and `/dev/random` and `/dev/urandom` (read only), each with a matching Landlock file rule, the way `/proc` is always bound. No `jail.json` field. No other device: not `/dev/tty`, `/dev/pts`, `/dev/shm`, block devices or the rest of `/dev`. A missing host node fails the launch closed (exit 125, D107).
2. **orch.** `builder/live.rs` `jail_file` adds a per-session `tmp` directory under the session's run dir as a third write root and sets `TMPDIR` to it. It is disposed of with the session, as the config dir is (D251). `/tmp` itself stays absent.
3. **Free check.** `1318-acp-handshake.py` runs a login shell inside the same jail (`sh -lc` with output redirected to `/dev/null`); the free pass fails if it fails, as the DNS check does (D318 item 2).
**Why.** Every builder Terminal call failed on the 2026-12-01 run: the jail has no `/dev`, so `/etc/profile`'s `>/dev/null` aborts the shell, and neither builder ran git or its tests, which the approved design expects (600-builder-session-design.md §4 step 4). These five devices are the set every POSIX shell and test runner assumes and expose no host data. By code reading this is not a regression of D290: no read or write root covered `/dev` or a temp dir before it either (`SYSTEM` in `live.rs`; `rusty_sandbox` adds no device rule), so the Landlock-only jail would also have refused the open. D290 turned EACCES into ENOENT. No CI case runs a shell inside the jail, so only the paid run showed it; item 3 makes the free pass catch it.
**Rejected.** Binding all of `/dev` (exposes the pty and other devices). A `devtmpfs` or `mknod` inside the namespace (not allowed in an unprivileged user namespace). Pointing the CLI at a non-login shell (works around one profile, not the missing devices). Binding the session `tmp` at `/tmp` (D290 binds roots at their real paths; `TMPDIR` is enough).
**Tag.** [default] · remind-me: mem_23c14fdf56a04adc831ac05a5b692119
**Key.** lel:1412:jail-dev-nodes-and-tmpdir
**Source.** Caller question from the #1318 toy-run thread, 2026-12-01, on PR #2057 (`1318-toy-run.md` § Result, finding 1); D290 item 4; `orch-jail` `src/ns.rs`; `rusty_orch` `builder/live.rs` `jail_file` and `SYSTEM`; 600-builder-session-design.md §4; D101, D107, D251, D318. It widens what the jail can open, so it is security-sensitive: it needs dottiusmaximus's independent review, as D318 did. Review, merge and ask-first gates still apply.

## D352. The builder prompt names INTENT.md and carries the claim's dependencies and failing profiles; toy runs commit their brief as INTENT.md

**Decision.** Implementation default inside the approved #600 design (§4 step 3, D66) and D188, from finding 2 of the D320 rerun:
1. `rusty_orch` `builder::prompt` names `INTENT.md` when the session's base commit has it, includes the texts of the claim's dependencies, and on a retry includes the failing profile names and counts. orch reads them host-side from the claim card, as it does when it assembles lens contexts.
2. Any later toy run commits its brief as `INTENT.md` in the toy repo's base commit, as the experiment repo does (D179), not only as the BBP brief.
No BBP tool for builders (D188 rejected c), no schema change.
**Why.** The v0 prompt carries the claim text only. The toy brief was board message 1, which a builder can't read, so each builder guessed the rules and they disagreed (exit 1 against exit 2 on a bad DAYS). That was expected for the run as built (D197 item 3 wrote the brief only into BBP), but §4 step 3 says a builder reads INTENT.md, its claim and dependencies, and the profile names with counts. For #1320 INTENT.md is already the base commit (D179); the dependencies and profile counts would be missing.
**Rejected.** Pasting the whole BBP brief into every prompt (the experiment's intent lives in INTENT.md, D18, D179). A BBP read tool for builders before the #726 gateway (D188).
**Tag.** [default] · remind-me: mem_01225970693c4bf9af47bd70203b9f10
**Key.** lel:1318:builder-prompt-inputs
**Source.** Caller question from the #1318 toy-run thread, 2026-12-01, on PR #2057 (`1318-toy-run.md` § Result, finding 2); `rusty_orch` `src/builder.rs` `prompt`; 600-builder-session-design.md §4; D18, D66, D179, D188, D197.

## D353. orch doesn't release a mux block whose program it has seen exit, so the row gets no false release note

**Decision.** Implementation default inside D104 and the mux's C76 contract, from finding 5 of the D320 rerun: orch's builder `release` skips a block whose program it has already seen exit, since there is no PTY left to free, and writes no note for it. Any other release refusal is still noted on the row. No mux change.
**Why.** Both rows carried "the mux refused: exited: the block's program is no longer running": orch asked to release blocks that had already exited, and the mux refuses release once there is no live program (`rusty_mux` server `state.rs`, C76). The note is noise that would hide a real release failure. It never affected the verdict: only `save:` notes fail the launch-pass rule.
**Rejected.** Making release of an exited block succeed in the mux (a mux contract change, owned by rusty_mux). Matching the refusal text in orch (brittle). Leaving the note.
**Tag.** [default] · remind-me: mem_516599e9176c4a6bb023d188956b4236
**Key.** lel:1318:release-skips-exited-block
**Source.** Caller question from the #1318 toy-run thread, 2026-12-01, on PR #2057 (`1318-toy-run.md` § Result, finding 5); `rusty_orch` `builder/live.rs` `release`; `orch-bbp` `src/mux.rs`; `rusty_mux` server `state.rs` `EXITED`; D104.
## D324. #596 slice 1b: `lens run --policy`/`--shadow` take `event` or `value:<N>`; default `event`, no shadow; aging in memory per run

**Decision.** `rusty_orch lens run --policy <p> [--shadow <p>]`, where `<p>` is `event` or `value:<N>` (N ≥ 1, the top-N claims per round). The default is `--policy event` with no shadow, which is today's behaviour. Naming the same policy on both flags is refused as a usage error. ValueDriven's rounds-waited aging (Q82 interim) is held in memory for one run only, like the cost breaker's window (PLAN S8), and is not persisted. N is a policy parameter like the D307 weights: it may change in Phase A and is frozen with them, and with the Q82 aging rule, before the Phase B paired runs (D36).
**Why.** D309 approved the flags; their shape is implementation detail, and defaulting to today's behaviour keeps the change inert until someone opts in.
**Rejected.** Persisting aging in the lens state record (a schema change for a rule Q82 may remove). Making `value` the default (D36: value becomes the default only by the pre-registered rule).
**Tag.** [default] · remind-me: mem_b5e26065f76342deab95383635db2256
**Key.** lel:596:policy-flags
**Source.** Coordinator's slice 1b proposal for PR #2022, 2026-11-30, answered by the expert; D309 approved the item but its exact shape was in the lost design file. D36, D307, D309; OPEN_QUESTIONS Q82; `crates/apps/rusty_orch/crates/rusty_orch/src/lens/run.rs` (breaker window per run).

## D325. #596 slice 1b: orch-store `ShadowRecord::v1` in `shadows.mmap`, one row per round when a shadow is set

**Decision.** orch-store gets `rusty_orch::ShadowRecord::v1` in `shadows.mmap`, positional bincode like `HuntRecord::v1`. There is one row per `round` call (one per pass per lens), written only when a shadow policy is set. Fields: task, run_started_ms, pass, lens; the run and shadow policy names; `ran: Vec<(claim u64, slot)>` and `shadow: Vec<(claim, slot)>`, in order; `values: Vec<(claim, u64)>` for every card that lens saw that round. The key is a hash of (task, run_started_ms, pass, lens). The row is saved right after the round, beside `keep(state)`, and a save failure halts the run like the other record saves. It is a new additive store file, not a migration. The store opens or creates it on the first shadow save, under the store lock, so a run without `--shadow` leaves no shadow file and never reads one; only `lens shadow` reads it (dottiusmaximus review, PR #2025 comment 7297653920).
**Why.** D309 approved shadow records. This shape records what Phase A measures, the divergence between the two policies (D36), and the value distribution that tunes the D307 weights and gives #708 its `min_value` (D75 Q1).
**Rejected.** Recording only rounds that diverge (loses the denominator and the value distribution).
**Tag.** [default] · remind-me: mem_3d85bff193154c1da2d571cc6eb86d7f
**Key.** lel:596:shadow-record
**Source.** Coordinator's slice 1b proposal for PR #2022, 2026-11-30, answered by the expert; D309 approved the item but its exact shape was in the lost design file. D36, D307, D309, D75 Q1; `crates/apps/rusty_orch/crates/orch-store/src/hunts.rs` (`HuntRecord::v1` pattern).

## D326. #596 slice 1b: `rusty_orch lens shadow` is a read-only divergence and value-percentile report

**Decision.** `rusty_orch lens shadow --state <dir> --task <t>` is read-only. It reports the rounds recorded, the rounds whose picks differ (as a set, or by order only), the jobs only in the run and only in the shadow, and value p50/p80/max over all rows. The p80 is #708's `min_value` (D75 Q1).
**Why.** D309 approved the command. Phase A measures divergence only (D36), and the report changes nothing.
**Rejected.** None offered.
**Tag.** [default] · remind-me: mem_2a7bcd91dca24b8b814f5efa50ff40ff
**Key.** lel:596:lens-shadow-report
**Source.** Coordinator's slice 1b proposal for PR #2022, 2026-11-30, answered by the expert; D309 approved the item but its exact shape was in the lost design file. D36, D309, D75 Q1.

## D327. #596: the orch-store question records are built in slice 2 ("the board asks")

**Decision.** The orch-store question records approved in D309 are built in slice 2 ("the board asks"), not slice 1b, because nothing produces a question before then. Their shape is settled in slice 2 against the rebuilt `596-value-scheduling-design.md`.
**Why.** Slice order inside an approved design; a record with no writer would be dead schema.
**Rejected.** Adding the question record in slice 1b.
**Tag.** [default] · remind-me: mem_4832bd95a99047a8a96afe5e7ed602e3
**Key.** lel:596:question-records-slice-2
**Source.** Coordinator's slice 1b proposal for PR #2022, 2026-11-30, answered by the expert; D309 approved the item but its exact shape was in the lost design file. D309; card #596 design v0 comment (2026-11-02).

## D332. #1635: re-running an ended agent block asks each time: resume the saved conversation or start clean

**Decision.** Asked whether re-running an ended agent block should resume its saved conversation or start clean, Nano chose option C, "Ask on each re-run". The re-run key prompts every time: **resume** (offered only when a provider session id was captured, as in `432-codex-session-resume-design.md` and `600-builder-session-design.md`) or **clean** (profile only). With no captured id the prompt offers clean alone and says why. The choice is one `resume: bool` field on the re-run request to orch, not a stored setting. The re-run itself is rusty_term handoff D338 (`docs/projects/rusty_term/handoff/DECISIONS.md`; agent blocks re-run through orch and the profile, never by argv replay). This is not approval of the design or of any paid run.

**Why.** Whether the agent remembers its conversation is something Nano sees, and the right answer depends on the run; a per-request field keeps it reversible.

**Rejected.** Always resume; always clean.

**Tag.** [stated] · remind-me: mem_f230e1bab258417b90c1b03fa0e7fdd0

**Key.** lel:1635:rerun-ask-resume-or-clean

**Source.** Nano, tap on option C of the decision card "Should re-running an ended agent block resume its saved conversation or start clean?" in the Mill_Board project thread, decision message `cmsg_017MoLbtrGAAcyE1PVPZXuN65s8Jux7FWET9JyXH8zrw8S`, 2026-11-30T18:24Z, relayed by the coordinator; rusty_term handoff D338; `1635-agent-block-rerun-design.md` § 5 (PR #2015, draft). First numbered D290 on the branch; main took D290 for #1412 S1, so this entry now carries its pending id and is stamped before queueing.
## D328. #1456: Survey's base call reads a detached worktree of `baseline`, not the operator's checkout

**Decision.** Build detail inside D300 and D313. The Survey base-behaviour call reads the base tree from a temporary detached worktree of `baseline` in `--repo` (`git worktree add --detach`, under the orch state dir, removed afterwards), the way the alien pass builds its trees (D99). `baseline` must be a full lowercase commit id present in `--repo`; otherwise the base call is skipped and logged, and the intent-line call is unaffected. A file named in the reply must be a blob at `baseline` (`git cat-file -t <baseline>:<path>` is `blob`), or it is dropped (D311 item 4).
**Why.** A HEAD check does not catch uncommitted changes in the checkout, so the tools could read files that are not the base. A worktree at the pinned commit reads exactly the base, follows the alien precedent and leaves the operator's checkout alone.
**Rejected.** Requiring `--repo` HEAD == `baseline`. `git cat-file -e`, which also accepts directories.
**Tag.** [default] · remind-me: mem_52fb59b002be4255908918c2a7875d16
**Key.** lel:1456:survey-base-tree-read
**Source.** let-em-loose-expert, 2026-11-30, #1456 slice 2 build question. D97, D99, D300.

## D329. #1456: Survey's intent-line call uses only adapters that enforce a tool-less call

**Decision.** Survey's intent-line call uses only providers whose adapter can enforce a tool-less call. This is a capability on the adapter, not a check on a provider's name. Other providers are skipped for that call and logged; they may still serve the base call. Config load refuses a `survey` entry that has no provider able to make the tool-less intent-line call, since that call runs on every task.
**Why.** Under D313 the intent-line call is brief-only. An adapter with no tool-less mode could read the operator's checkout, which breaks that premise and the filtered-view rule (D138). Skipping per call keeps such providers usable for the base call; refusing a config that can never seed fails early.
**Rejected.** Refusing such providers in `survey.providers` at config load, which would also bar them from the base call. Trusting `Tools::None` on an adapter that ignores it.
**Tag.** [default] · remind-me: mem_7f3680fe1c314c7fad4b0fe5f0b3e3fa
**Key.** lel:1456:intent-call-toolless
**Source.** let-em-loose-expert, 2026-11-30, PR #2024 Codex P2 on `lens/survey.rs:157`. D313, D138, `orch-codex/src/lens.rs`.

## D330. #1456: Survey's base-behaviour call goes to no cloud provider until the filtered view exists

**Decision.** Until a filtered-view slice lands, Survey's base-behaviour call is not sent to any cloud provider. D313 limits that call to CLI providers, and every CLI adapter is cloud, so the call is skipped and logged on every task for now. Intent-line claims are unaffected, and base claims stay optional at the seal. A test proves that no cloud adapter receives a base call. The filtered view is open as Q84.
**Why.** The approved design allows a cloud provider to read only the filtered view (D138), and `sensitive` stays local (D59). The current base call reads a detached worktree (D328) that hides no `sensitive_paths`, whose `.git` file points at the full repository, and whose context class is a fixed `Internal`. Holding the optional base call is the smallest fail-closed step, and it is easy to reverse. This does not reverse D302: base claims are held until their approved precondition exists.
**Rejected.** b) Building the filtered view in #2024: where `sensitive_paths` come from is not settled, and a new `lens run` flag is ask-first. c) Sending the base call to local providers, which contradicts D313 (tool use needs CLI providers).
**Tag.** [default] · remind-me: mem_166ce91990d7483d8be62a2c47f7297a
**Key.** lel:1456:survey-base-call-held
**Source.** let-em-loose-expert, 2026-12-01, PR #2024 review blocker (shared `baileyrd` login, treated as a reviewer). Design § Survey Input; D59, D138, D302, D313, D328.

## D331. #1456: how `bbp open --baseline-skip` matches and checks profiles

**Decision.** Build detail inside D304 item 2. `--baseline-skip` takes comma-separated profile-name patterns: exact, or a prefix match when the pattern ends in `*`. Each pattern must match at least one profile. A matched profile is refused `bad_claims_config`, with the reason, when it is `suite:base`, when it has no argument containing `/`, or when any argument containing `/` does not match a `protected` glob (`profiles::path_matches`). Also refused: `--baseline-skip` without `--base`, an empty `protected`, and a skip that leaves no profile to run. Skipped profiles are not run at base. The stored `Baseline` gains `skipped: Vec<String>`: the resolved profile names, sorted, serde default and not written when empty, so existing baseline files and digests are unchanged. It is covered by `baseline_digest`. Results for skipped profiles are left out of `profiles`, so `green()` and `red_detail()` are unchanged.
**Amended.** 2026-11-30, after Codex P2 findings on PR #2028: a matched profile is also refused when its name does not start with `suite:` ("is not a `suite:` test profile; build and other profiles must pass at the base"), so a build profile whose args are all protected sources cannot be skipped (D304 item 2). Before the protected match, every path argument of a skipped profile must be a normal relative path (no empty, `.` or `..` segment, not absolute), since `**` would otherwise match through `..`. Seed-suite profiles are therefore named `suite:*` and list their test files as separate args.
**Why.** A host `Profile` has only `name`, `program` and `args`, so its args are the only paths the host can check against `protected`; anything else fails closed. D304 requires `suite:base` and the build profiles to pass. Storing resolved names pins the exact skipped set.
**Rejected.** A path list on `Profile` (profile-set format change). Storing the patterns. A new rejection code.
**Tag.** [default] · remind-me: mem_cc00296baaf54724b748e3a731d31b52
**Key.** lel:1456:baseline-skip-matching
**Source.** let-em-loose-expert, 2026-11-30, #1456 slice 5 build question 2. D303, D304; `rusty_bbp_host/src/baseline.rs`, `profiles.rs`.

## D333. #1354: orch-store segments plan defaults: all tables, legacy fold first, per-directory cutover, readers read-only for records, G4 from phase M

**Decision.** The #1354 plan (`1354-orch-store-segments-plan.md`) is built on these choices inside the accepted paged-records design (STORAGE-PAGED-RECORDS-DESIGN.md §10 phase 4, §11). Code waits for phase 3 (#1647, #1648, #1649), phase M (#1112) and Nano's approval of the plan (D25).
1. **Scope.** All tables in an orch-store directory migrate in one command: goals, assignments-v2, meters, taints, probes, hunts, lens-states, builder-sessions, watch, lens-records and lessons. The card's "three stores" is out of date.
2. **Legacy read-through retired first.** An earlier PR folds each v1 `assignments.mmap` record into `assignments-v2` (`AssignmentRecord::from`) for goals with no v2 record, checks that `load_factory` returns the same Factory for every goal, and moves the v1 file aside. Segments never sees a legacy table. The fold is a data change; Nano allowed it to merge and run if Q79 finds the file (D334, E2).
3. **Cutover per directory, all or nothing.** The command holds `<state>/lock` and a fresh `<state>.segments/lock` throughout, clean-closes each source table with the opener for its layout (never through `Store::open`, whose layout depends on the build), runs `migrate_to_segments` on each table, verifies, records the cutover in the new directory, and stops. The operator swaps the directory names (ADR-0066). The new binary opens segments only. An old-layout or mixed directory is refused with `NeedsMigration`. There is no dual-layout path and no migrate-on-open. Rollback before the first write: the previous binary on the untouched source. After it: `migrate_to_map` per table into a fresh directory, with orch stopped. Merging the switch PR is a schema/data change and needs Nano's yes.
4. **Static readers.** `read_builder_sessions`, `read_lens_reviews`, `read_meter` and `read_taints` keep taking orch's existing dir lock and open segments under it. They never write a record, so D111, D137 and D199 still hold. Engine housekeeping (lock files, temp and hint cleanup, the torn-tail recovery `Store::open` would also do) is allowed, and the "writing nothing" doc comments are reworded to say records.
5. **G4.** The target is set by #1112 (phase M). The plan assumes orch-store is not body-heavy unless phase M says so.

**Why.** Design §11 already fixes the per-consumer command, the fresh destination, the operator swap and both rollback windows. Card #1354 leaves retire-vs-migrate of the legacy read-through to the expert, and retiring it first keeps one record type per table in the segment code. A read-only engine segment reader is not in the accepted design and would be an ask-first public API change. D199's "read-only" is about records and the dir lock, and point 4 keeps both.

**Rejected.** Migrating only "three stores". Migrating the legacy table to segments and keeping the read-through. Opening both layouts in one binary until phase 5. Auto-migrating on open. Per-table cutover. A new engine read-only segment reader.

**Tag.** [default] · remind-me: mem_40c0e01d3fa148359a991902e6155b45

**Key.** lel:1354:orch-store-segments-plan-defaults

**Source.** let-em-loose-expert, 2026-11-30, answering the #1354 planning thread. STORAGE-PAGED-RECORDS-DESIGN.md §7.2, §10, §11, §12 G4, §13 PAGED-T7/T8; `crates/apps/rusty_orch/crates/orch-store/src/lib.rs`; card #1354 prompt; D111, D137, D199. The new `rusty_orch store` commands (E1) and the legacy fold (E2) were approved by Nano in D334.

## D334. #1354: Nano approves the orch-store segments plan, the two `rusty_orch store` commands (E1) and the legacy fold if Q79 finds the file (E2)

**Decision.** Nano approves `1354-orch-store-segments-plan.md` (PR #2019) as recommended. Option A: "Plan approved (D25), the two rusty_orch store commands allowed (E1), and the legacy fold allowed if Q77 finds the file (E2). Code still waits on phase 3 and phase M." (The card said Q77; that question is now Q79, renumbered because Q77 was taken by other PRs.)
1. **D25.** The plan is approved, and #1354 code may start once its dependencies land: #1647, #1648 and #1649 (paged phase 3) and #1112 (phase M).
2. **E1.** Two new public commands are allowed: `rusty_orch store migrate --state <dir> --to <dir>` and `rusty_orch store rollback --state <dir> --to <dir>`. The approval covers these two only. Any other new `rusty_orch` command or flag is still ask-first (D199).
3. **E2.** If Q79 finds a v1 `assignments.mmap` in a real orch state directory, the legacy fold (D333, point 2) may merge and may run on that state. The fold renames the v1 file and never deletes it. If Q79 finds no such file, the retire PR only drops the read-through and refuses directories that still hold the file.

Not covered, and each still needs Nano's own yes: merging the PR that switches orch to segments (E3, defaults point 3), and running `store migrate` or `store rollback` on real data. Nano runs the BaileyAi steps himself. Review by dottiusmaximus and the merge rules still apply.

**Why.** New public commands and data changes are ask-first (`LEL/SPEC.md` § Constraints, D199), and code waits for design approval (D25). He chose the recommended option, which follows the accepted paged-records design.

**Rejected.** Option B "Approve plan, no legacy fold" (refuse directories that still hold v1 `assignments.mmap` and handle them case by case). Option C "Change the plan first".

**Tag.** [stated] · remind-me: mem_5656ed0607ef408cb836f8c2932f95c1

**Key.** lel:1354:orch-store-segments-plan-approved

**Source.** Nano tapped option A "Approve as recommended" (chosen_by `user_017VLiNhKozoDrKfnzzxWqhg`, 2026-11-30T19:26:58Z, record `cmsg_014AqbZs58L565hMV2pFkCX545aPgKe5jhqGQuWRnwuiBa`) on hearthbot decision card `cmsg_014AqbZs58L565hMV2pFkCX5KQuxNZpohBntpbTPq1spD7` ("Approve the orch-store segments plan and its asks E1 and E2?"). The card was posted in thread `cmsg_014AqbZs58L565hMV2pFkCX5PkXaVSY4PXriiEbBK6B5rz`. E3 is excluded per that thread's message `cmsg_014AqbZs58L565hMV2pFkCX5KCWfxKRVntkmYbRQ6gNg5K` ("Merging PR 3 is a separate yes later"). This confirms D333.

## D346. #596 slice 2: the five gaps are read from the card's current-epoch scoring evidence, most specific first

**Decision.** A pure orch-lens function names the gap of an open claim that is not a question (`is_question` claims keep their proposal slots and are never asked). It reads only the claim's scoring evidence items in its current epoch. orch-lens `Item` gains `epoch` and `scoring`, copied from `EvidenceView`. `Card` gains `author: PrincipalId`, the claim message's poster, which `lens::bbp::Session` already keeps in `authors`. All three are already returned by BBP, so there is no BBP change (D36). `Card::disputed()` is left as it is. The first match in this order is named:
1. **untested risk:** a counter item whose kind is not `executed`, with no `executed` item at a later message id;
2. **contested:** at least one support item and one counter item;
3. **no execution:** no `executed` item;
4. **no source:** no `cited` item;
5. **single author:** fewer than two distinct authors of support items (the addendum's default `min_authors`; the task's own value is not on the card).

A claim with no match is not asked. The labels are the design's five; only the check order differs.
**Why.** Every gap comes from fields the claim card already carries. If the checks ran in the design's list order, untested risk could never fire, because any claim that reached it would already have matched an earlier gap. The definitions and their order are policy parameters like the D307 weights: they may change in Phase A and are frozen before Phase B (OPEN_QUESTIONS Q86).
**Rejected.** The design's list order as the check order (gap 5 unreachable). Reading the task's `min_authors` (more plumbing, for a value that defaults to 2). Changing `disputed()`, which counts every epoch for its existing callers.
**Tag.** [default] · remind-me: mem_d045d4ee871e424faa73c8842d580349
**Key.** lel:596:gap-detection
**Source.** #596 slice 2 shape questions from the builder of PR #2025's stack, 2026-11-30, answered by the expert. `596-value-scheduling-design.md` §2; D36, D307; addendum § accept line; `rusty_bbp::claims::{ClaimView, EvidenceView}`; orch-lens `card.rs`, `lens/bbp.rs` `Session.authors`.

## D347. #596 slice 2: a lens's optional `gaps` list routes asks; rotation per gap kind, never the claim's author

**Decision.** Each lens entry in the lens config may carry `"gaps": [...]` with the words `no_execution`, `single_author`, `contested`, `no_source` and `untested_risk`. It is parsed into `Lens::gaps: BTreeSet<Gap>`, is optional with an empty default, and is added to the lens keys. An unknown word is refused, naming `lenses[i].gaps`. A non-empty list on a lens with no `may_post.evidence` is refused, because an answer is an evidence post. A lens may be asked about a gap on a claim only when all of these hold:
- it lists that gap;
- it follows one of the claim's domains;
- it is not the claim's author (`Card.author`);
- its blind outcome on the claim is recorded in the current epoch;
- it has no other job on the claim scheduled or in flight;
- it has not been asked that gap on that claim in that epoch.

Among the lenses that qualify, the one with the fewest question records for that gap in the task is asked, with ties going to config order. Its providers are its usual routed, cleared list, with any provider that already answered that gap on that claim moved to the end.
**Why.** `answers` is already a `Card` field, and a list on each lens keeps a lens's config in one place (D309 approved the Policy config). The rotation and the author rule follow Nano's approval with changes on 2026-11-02: "#596 approved with lens rotation" (his saved record, remind-me capture cap_58e514f9f3d94b3da5d26c0b8a118dd3). The detail is in remind-me mem_f4df31cb57b840bc8f88e140b13ba3cc: "lens choice rotates across eligible lenses/models per gap kind and never asks a claim's author". The rebuilt design §2 says instead "the first lens whose config `answers` that gap kind". That wording comes from the v0 card comment (2026-11-02 17:04Z), written before the approval, and the rotation supersedes it. The slice 2 PR corrects §2.
**Rejected.** First-matching-lens routing (the v0 wording, replaced at approval). A top-level map from gap to lenses (it would split a lens's config into two places).
**Tag.** [default] · remind-me: mem_66fabeb2e5f6477d8c782b2b0e385316
**Key.** lel:596:gap-routing
**Source.** #596 slice 2 shape questions, 2026-11-30, answered by the expert. D309; capture cap_58e514f9f3d94b3da5d26c0b8a118dd3; mem_f4df31cb57b840bc8f88e140b13ba3cc; card #596 design v0 comment (2026-11-02 17:04Z); orch-lens `config.rs`.

## D348. #596 slice 2: an ask is a scheduler-made `Slot::Ask(Gap)` job, offered only to a policy that asks

**Decision.** An ask is its own job, with a new `Slot::Ask(Gap)`. It is not a suffix on an ordinary review job. A pure orch-lens function `asks(config, cards, state, asked)` makes one ask job for each open, non-question claim with a gap (D346), for the lens that routing picks (D347). The job has:
- `Phase::Informed`, since that lens has already made its blind pass;
- the lens's usual `allowed` posts for the card;
- a `suffix` holding one static template per gap: five `&'static str` constants, since the card itself is rendered as usual.

`Policy` gains `fn asks(&self) -> bool`, false by default and true for `ValueDriven`. `round` offers the scheduled jobs plus the asks only to a policy that asks, and `only_scheduled` checks the picks against that offered set. A policy still cannot make a job, or change one. The #594 rules:
- **Blind first:** the lens's blind outcome must be recorded first.
- **No self-review:** the claim's author is never asked.
- **One in flight:** the key `(lens, claim, Ask(gap))` is tracked like any job, and a lens gets at most one job per claim at a time.

An ask settles like an informed review: the lens's `Progress` is updated with its foreign count and epoch. Its outcome goes to a new `Report::asks`. `ValueDriven` treats ask jobs like any other job: a claim whose only offered job is an ask still counts as wanting, and asks fall within its top-N claims. The `asked` index is rebuilt at run start from the question records and passed in `View`. It is not kept in `State`, so `LensStateRecord::v1` is unchanged. The ShadowRecord slot codes gain 512 + the gap code for asks. This adds code values and keeps the v1 layout; an older reader refuses them as corrupt.
**Why.** A suffix exists only on a review the scheduler already owes. With a suffix, a gap on an idle claim could never be asked, and records could not tell a review from a question. A slot of its own reuses the one-in-flight key and keeps slice 1's `only_scheduled` guarantee unchanged. `EventDriven` never sees an ask, so `--policy event` keeps today's behaviour (D324).
**Rejected.** The ask as a suffix on a review job. Letting a policy build jobs. Keeping the asked index in `State` (a `LensStateRecord` schema change).
**Tag.** [default] · remind-me: mem_c8c7b9ccc8f742eabcf0621ada73a571
**Key.** lel:596:ask-slot
**Source.** #596 slice 2 shape questions, 2026-11-30, answered by the expert. orch-lens `schedule.rs` (#594 rules), `round.rs` `only_scheduled`, `policy.rs`; orch-store `shadows.rs` slot codes; D324, D325.

## D349. #596 slice 2: orch-store `QuestionRecord::v1` in `questions.mmap`, one row per ask that made a call

**Decision.** orch-store gets `rusty_orch::QuestionRecord::v1` in `questions.mmap`, in positional bincode like `ShadowRecord::v1` and `HuntRecord::v1`. Fields:
- `id`, `revision`;
- `task`, `run` and `pass`, as in the shadow row;
- `claim: u64`, `epoch: u32`;
- `gap: u8`: 0 no execution, 1 single author, 2 contested, 3 no source, 4 untested risk;
- `lens`, and `provider`, the provider the call ended on;
- `value: u64`, the claim's value when it was asked;
- `asked_ms: u64`;
- `outcome: u8`: 0 answered, 1 failed;
- `posts: Vec<u64>`, the message ids that landed.

The key is a hash of (task, claim, epoch, gap, lens). A row is written only when a call was made (`Answered` or `Failed`). `Stopped` and `Exhausted` write nothing, so that lens is asked again later. The row is saved right after the round, beside `keep(state)` and the shadow row, and a failed save halts the run like the other record saves. It is a new store file that adds data, not a migration. Known limit: a crash after the post and before the save asks the same lens once more, as #1492 accepts for rounds. The store opens `questions.mmap` only when a policy that asks reads it or saves an ask, so a run without a value policy neither creates nor reads it (same review finding as D325's shadow table, PR #2025 comment 7297653920).
**Why.** D309 approved question records, and D327 left their shape to slice 2. These fields are what rotation needs (D347), what the fork trigger "contested on two consecutive asks" needs (design §3), and what Phase B measures.
**Rejected.** A D92-style write-ahead row (more machinery, to avoid a rare duplicate ask). Recording asks that made no call.
**Tag.** [default] · remind-me: mem_1fd3ebba61864bd1af5293a6d7d8c79d
**Key.** lel:596:question-record
**Source.** #596 slice 2 shape questions, 2026-11-30, answered by the expert. D309, D325, D327; design §3; orch-store `shadows.rs`, `hunts.rs`.

## D350. #596 slice 2: asks run only under `--policy value:<N>`; a value shadow reports its ask picks but asks nothing

**Decision.** Asks run only when the run policy asks, which today means `--policy value:<N>`. Under `--shadow value:<N>` the shadow policy is offered the asks too, and its ask picks appear in the ShadowRecord's shadow list (`lens shadow` counts them as jobs only in the shadow). Nothing is asked and no question record is written. The slice is:
- the gap function and the new `Card`/`Item` fields;
- the lens `gaps` config;
- `Slot::Ask`, the `asks` function and `Policy::asks`;
- `QuestionRecord::v1` and its save;
- the shadow slot codes.

There is no new CLI flag. Fork and collapse stays slice 3.
**Why.** Phase A measures what the value policy would have done, asks included, at no cost (D36). The default `--policy event` stays inert (D324). A new flag would be API outside D309's list.
**Rejected.** An `--ask` flag. Asks under `EventDriven`.
**Tag.** [default] · remind-me: mem_0227d22682394b8ab41039bbbac13df2
**Key.** lel:596:asks-scope
**Source.** #596 slice 2 shape questions, 2026-11-30, answered by the expert. D36, D309, D324, D325.
## D335. #1412 live-token spike passed with gaps; S4 waits for a gateway slice that closes the beta-header merge, a reloadable key and token refresh

**Decision.** The one live-token spike D321 approved (prompt and rules in `1412-gateway-oauth-spike.md`) ran on BaileyAi on 2026-12-02 and **passed**. Result as reported by the session that ran it:
1. **Build and CLI.** `rusty_agent_gateway` from origin/main c3ee4612d; Claude CLI 2.1.332 with a scratch `CLAUDE_CONFIG_DIR` holding no credentials, `ANTHROPIC_BASE_URL=http://127.0.0.1:18412` and a placeholder `ANTHROPIC_AUTH_TOKEN` (replaced by the gateway). `claude -p "say ok"` printed "ok", exit 0. The token appeared in no line of output or logs.
2. **Route.** An `ai` backend, provider `openAI` (sends the body unchanged and streams the reply through), `hostOverride: https://api.anthropic.com`, on an exact route path `/v1/messages`, with policies `urlRewrite.path.full: /v1/messages`, `backendAuth.key` = the OAuth access token, and `requestHeaderModifier.set` of `anthropic-version: 2023-06-01` and `anthropic-beta: oauth-2025-04-20,claude-code-20250219`.
3. **Upstream auth.** `Authorization: Bearer <access token>`, `anthropic-version`, and `anthropic-beta` including `oauth-2025-04-20`.
4. **Refresh (untested).** The login is `~/.claude/.credentials.json` `claudeAiOauth.{accessToken, refreshToken, expiresAt (epoch ms), refreshTokenExpiresAt, scopes, subscriptionType, rateLimitTier}`; the access token lasts about 4 hours. The gateway reads `backendAuth.key` once at startup, with no file or env source and no reload, so an expired token gives 401 until restart.
5. **Gateway gaps.** (1) The `host` backend builds only `http://` upstream URLs, so no TLS pass-through. (2) The `ai` backend forwards no client headers, and `set` replaces the client's `anthropic-beta` instead of merging it: 2 of the CLI's 3 calls got 400 (`output_config`, `context_management`) and the CLI retried without those features. (3) The `anthropic` provider translates from the OpenAI format and sends `x-api-key`, not a Bearer token. (4) Token usage is parsed only in the OpenAI format, so 0 tokens were logged. (5) The key is inline YAML only. (6) Only `/v1/messages` was routed; the CLI's other calls (such as the metrics opt-out check) failed harmlessly.
6. **Cleanup.** Gateway stopped, `/tmp/lel-1412-spike` deleted, nothing committed.

**Sequencing (S4).** A pass on this config is not enough for S4 to switch over. S4's orch-side `net` writing and CLI wiring may be built and tested behind the current path, but orch does not point builders at the gateway, and D166's read-only `~/.claude` root (as delivered by D251) is not removed, until a gateway slice has merged that closes gap 2 (merge the client's `anthropic-beta` with the required `oauth-2025-04-20` instead of replacing it), gap 5 (a key source the gateway re-reads without a restart) and token refresh, and a run longer than one token lifetime has passed. Gaps 1, 3, 4 and 6 do not block S4: the `openAI` pass-through route works, and usage parsing for Anthropic's format is a follow-up (needed before gateway token counts feed spend, D321 does not rely on them). Ask-first items in that slice (726-sandbox-design §11), each needing Nano's yes before it is built or done: a new gateway config field for a file- or env-sourced, reloadable key (public API); the refresh mechanism, since it decides how the gateway stores and refreshes Nano's login (credentials) and may write `~/.claude/.credentials.json` on BaileyAi (host write); any further live-token run, since D321 approved one; and the gateway service or systemd unit on BaileyAi (host write, deployment). The beta-header merge is gateway behaviour inside the approved route and is not ask-first by itself.

**Why.** D322 item 7 and the spike doc require the result here before S4 relies on it. With a ~4 h token read once at startup, every builder run longer than the token's remaining life would fail with 401 mid-run, while D166's path works today; removing it first would trade a working login for a broken one. Replacing `anthropic-beta` silently disables CLI features on every call. Building S4 behind the current path keeps the work moving and is reversible.

**Rejected.** a) Start S4 now on this config, removing D166's root: breaks long builder runs at token expiry and drops CLI beta features. b) Restart the gateway on a timer to re-read the key: still needs an inline-key rewrite (a host write of the token) and drops in-flight streams.

**Tag.** [default] · remind-me: mem_2568cfb4ca43487bb6940e62a0bd3cc2. The result is agent-reported, not Nano's words.
**Key.** lel:1412:gateway-oauth-spike-result
**Source.** Remote Control session on BaileyAi ("ai"), run on Nano's request "can you connect and run it", thread message `cmsg_014AqbZs58L565hMV2pFkCX5DkakrXSvjVMfCwQG481ppS` (author `user_017VLiNhKozoDrKfnzzxWqhg`, 2026-12-02T00:22:29Z) in the #1412 thread `cmsg_014AqbZs58L565hMV2pFkCX57R3gYoTVeeXhtbHkCNdLh1`; its report relayed by the caller and recorded by let-em-loose-expert. `1412-gateway-oauth-spike.md` § After the run; D321, D322 item 7, D166, D251, D101; 726-sandbox-design §9.5, §11.

## D336. #1397 calibration design defaults

**Decision.** Build defaults for 1397-calibration-design.md, inside D28, D29, D37, D88, D92 and D112:
- **Clock.** orch-store dates each `AcceptLine` settlement with an insert-only `settlement_seen` stamp (`seen_ms`, `seen_rev`, later `horizon_rev`), written by `lens run` and `calibrate`, plus `horizon_ms`. The outcome is folded from `bbp why --at horizon_rev` and never stored. A horizon first looked at more than a day after day 14 is missed and its outcome is unknown, since the log can't date a reversal (Codex review of PR #2020, comment 4744664340).
- **Outcomes.** Reversed: leaving `Accepted` through contrary executed evidence (a reopen counts even if re-accepted), a contrary executed result on an acted-on claim, a later `Human` step out of `Accepted`, or a failed `golden:` profile in the D112 report named on the settlement. Held: none of these by the 14-day horizon. Unknown: horizon not reached or missed, `Dep` or `Intent` reopen, `intent_changed`, superseded, abandoned. `Human` and `Choose` settlements are not units.
- **Proposal rule.** Cells need 20 known outcomes; 90% Wilson interval against the accept line's nominal `p = 1/(1+3^(−score/4))`; one change per version: a line ±2, cited or opinion ±1, executed pass and fail together at 2:1. Floors: opinion never reaches accept alone, opinion < cited < executed pass, `accept_at_strict` ≥ `accept_at` + 2. Carrying-kind ties go executed, cited, opinion.
- **Rule files** live at `docs/projects/let-em-loose/rules/confidence-vN.json`.
- Slice 2 (the read-only report) waits only on design approval, not on #1322.
**Why.** Implementation detail inside D37, D28, D29, D88, D92, D112 and the claims addendum's confidence formula and 2:1 weight. Outcomes are recomputed from the stamps and the log, so every choice can be undone.
**Rejected.** Dating from bbp file times (copies and restores change them). A horizon counted in log steps, which would reverse D37. Storing outcomes. Letting fail fall below twice pass.
**Tag.** [default] · remind-me: mem_0aa737c58b27455da10ea61be37b6d2c
**Key.** lel:1397:calibration-build-defaults
**Source.** let-em-loose-expert, 2026-11-30, answering #1397 design questions 1–8.

## D337. #1397: calibration design approved, Q80 a, Q81 a

**Decision.** Nano approved 1397-calibration-design.md, including everything its "What this approval covers" lists: the read-only `rusty_orch calibrate` command and its flags and output, the `settlement_seen` orch-store record, and the additive `ClaimsConfig.weights` BBP change (built only if a weight change is approved). Q80 a: any approved rule change, line or weight, closes #1397. Q81 a: claims opens are held to Nano's approved confidence rule through a human-only host record of the current rule version, as D115 does for erosion limits; an open whose claims config doesn't match it is refused.
**Why.** The data may only justify a line change, so the card shouldn't force a schema change (Q80). D115's reason applies directly: an agent opening a task must not pick the numbers (Q81).
**Rejected.** Only a weight change closes the card. No check on which claims config an open uses.
**Tag.** [stated] · remind-me: mem_dd0a9cf40ef74c87b33b0c5662817b84
**Key.** lel:1397:design-approved
**Source.** Nano, PR #2020 comment 7289717587 (2026-11-30T19:38:36Z), "approve design, Q77 a, Q78 a" (asked as Q77 and Q78; renumbered Q80 and Q81 because PRs #2022 and #2019 use Q77 and Q79); confirmed as his own by his tap of "Yes, that's mine, build" on decision card cmsg_014AqbZs58L565hMV2pFkCX5UeS5tNnokVmZcaGCjLxQhr (thread cmsg_014AqbZs58L565hMV2pFkCX5FWhQJyuoYx1spNLfnkbQx9), 2026-11-30T19:39:20Z. Closes OPEN_QUESTIONS Q80 and Q81.

## D338. #1456: `lens seal` stores nothing; admission recomputes the seal in `rusty_orch builder`

**Decision.** Build detail inside D304 to D306.
1. `lens seal` prints the seal report and manifest as JSON and stores nothing in orch-store or BBP. The seed commit carries the seed task id as a trailer (D306). Every later check (design-builder admission, a re-seed's parent) recomputes the seal from that task's BBP log.
2. The seal takes the seed task's `baseline` from its accepted candidates' `base`. The host holds that equal to the pinned baseline when `protected` is set (addendum § Protected test paths). Differing bases fail closed.
3. Design-builder admission is a precondition in `rusty_orch builder` (`builder/live.rs`), checked before the pure `orch_lens::builder::admit`, which is unchanged (no new `Refusal` variant). It applies to builders on claims outside the `tests` domain; tests-claim builders (seed work) skip it. A failure is reported as `intent_unsealed`, or as the seal failure, in orch's admission report.
4. Admission needs the real task's pinned baseline before any candidate exists, so it waits on a verified baseline lookup (the open `bbp baseline` escalation). An operator-stated baseline must not feed this gate. Until then the lookup sits behind a seam that is faked in tests, and the gate is not enabled.
**Amended.** Item 4: the verified lookup is `bbp profile-set` (D339). #2031 (slice 5c) adds only the producer, `bbp profile-set`, and the shared `rusty_bbp::paths` matcher; the lookup is then available, but nothing reads it yet and no gate is enforced. The Survey base call reads `baseline` from it in #2032 (slice 5d). `lens seal` in #2048 (slice 5e) reads `baseline` and `protected` from it, and the admission gate is still not enforced there. The design-builder admission gate reads it and becomes active only in #2049 (slice 5f), under that slice's admission-gate-scope decision; until then the faked seam stays and no builder is refused for an unsealed base.
**Why.** The design says no orch-store schema, and D306 already authenticates seals by recomputing them from BBP. Keeping `admit` pure and unchanged avoids an orch-lens API change. Candidate `base` is enforced by the host, so the seal needs no lookup; admission before any candidate does.
**Rejected.** An orch-store seal record. A new `Refusal` variant in orch-lens. Trusting an operator-stated baseline at admission.
**Tag.** [default] · remind-me: mem_5d100b7c791947129d4814de9ce389b3
**Key.** lel:1456:seal-output-and-admission
**Source.** let-em-loose-expert, 2026-11-30, #1456 slice 5 build question 3. D304, D305, D306; `rusty_bbp/src/record.rs` (`Candidate.base`); `orch-lens/src/builder.rs`; `rusty_orch/src/builder/live.rs`.

## D339. #1456: read-only `bbp profile-set` prints the digest-checked frozen profile set without env values; the glob matcher moves to `rusty_bbp::paths`

**Decision.** Nano chose option a).
1. **`bbp profile-set --dir D --task T`.** A new read-only host command. It loads the task's frozen profile set through `profiles::load(dir, task, profile_digest)`, so the digest is checked, and prints `{"baseline": str|null, "protected": [..], "test_paths": [..], "profiles": [{"name", "args"}]}`. It never prints env values, and it leaves out the other fields (`program`, `read_roots`, `limits`, `tree`, `erosion`). It exits non-zero, with nothing on stdout, for an unknown task, a missing profile set or a digest mismatch. orch reads `baseline` and `protected` from it for the Survey base call, `lens seal` and design-builder admission.
2. **One glob grammar.** `path_matches` and its helpers move unchanged into a new `rusty_bbp::paths`. The host re-exports them, so its call sites are unchanged, and orch matches `protected` with the same code the host uses (addendum § Protected test paths).
**Clarified.** `bbp profile-set` prints each profile's `args` verbatim in its JSON output; only `env` values are left out. orch may log that output. Profile args are therefore not a place for secrets: put credentials and other secrets in `env`, which is never printed, and never in `program` or `args`.
**Why.** The frozen profile set is the only digest-checked source of `baseline` and `protected`. Leaving env values out keeps credentials out of orch's output and logs. One matcher can't drift from the host's (the card's recommendation reason).
**Rejected.** b) Printing the whole profile set, env values included. c) Neither for now: the seal and admission gate would wait, and Survey would keep the unverified `--baseline` flag. Earlier: a narrower `bbp baseline` command (card withdrawn in favour of this one), an orch dependency on `rusty_bbp_host`, and orch parsing the profile file itself.
**Tag.** [stated] · remind-me: mem_8e13b3485b334c50bb360462f1a3b6a4
**Key.** lel:1456:profile-set-read
**Source.** Nano tapped option A "Yes, without env values" ("Adds bbp profile-set, which prints baseline, protected, test paths and profile args but no env values; moves the glob matcher unchanged into rusty_bbp.") on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE48gxynXEaPd4dNc7gdj1Fae` ("Let orch read a task's frozen profile set through a new read-only bbp profile-set command?"), in the thread "Build Survey and Intent lenses" `cmsg_01WgyiM31RsSnZTgNuPX2VE4RyXjKQkHs2kZdQ7p5P8Lnt`. The platform's tap record `cmsg_01WgyiM31RsSnZTgNuPX2VE45h8mFL6ha8yFC2Zh1bkoLS` shows it was chosen by `user_017VLiNhKozoDrKfnzzxWqhg`, Nano's account (as in D302 and D303), at 2026-11-30T19:41:06Z. Read by the expert. The narrower card `cmsg_01WgyiM31RsSnZTgNuPX2VE42RDqv4XkAPPqid3mxB6ojm` was withdrawn unanswered. Amends D338 item 4; closes Q87. Ask-first items approved: a public host CLI command and a public function in `rusty_bbp`.

## D345. Token broker for cloud agents: separate service on a separate host; v1 auth is a per-environment bearer plus a repo allowlist, no Mill Board grant check

**Decision.** Nano approved the GitHub App token broker design note v3 (Millwright G1/O2).
1. **Placement.** A separate small service on its own host. Not inside `rusty_orch`, the BBP host or the Mill Board server.
2. **Auth, v1.** One bearer per cloud environment (stored hashed on the broker) plus a `(family, repo)` allowlist, fixed permissions and 1 h tokens covering one repo. No Mill Board `agent_register` grant check, and no trusted `agent_id`/`agent_key`. A board-signed, card-bound assertion is a later option once repo-level grants exist.
3. **Limits and audit.** 30 mints per hour and 10 live tokens; audit log kept 90 days and forwarded off the host; alerts go to Nano by push or email.
4. **Gates.** Tier Normal, filed under the rusty_mill row of PRIORITIES.md; switched on only after the g1 ruleset change is live and g1 test E has run.
5. **Still open for Nano.** Hostname, host operator and the dependency list, decided when the work order proposes them (ask-first).
**Why.** Keys stay off the orch host (no TLS server, shared uid), and a separate host narrows the blast radius. A board grant check adds no real boundary in v1 because any connector sign-in can self-register an `agent_id`.
**Rejected.** The board-grant check (the draft of Q88). Running the broker inside orch, the BBP host or Mill Board (a board compromise would become a repo-write compromise).
**Tag.** [stated] · remind-me: mem_a816bec0f00d4b2580bf1545c9426482 (same decision as `mw:token-broker-approved`, mem_859a558d891e44ee96fa372200ff1f35)
**Key.** `lel:general:token-broker-placement-auth`
**Source.** Nano, direct chat turn "I posted comment 01a237aa-d1c3-7553-9f75-3798b8d460b2 on card #24", Claude Code session_017VLiNhk3mdDgxhgh5hL7V3, event 35c7921e-b339-48f5-890f-a5b69dceabc8 (desktop_app, 2026-12-02T16:53:58Z), read by the expert with list_events. The comment text is Mill Board card #24, comment 01a237aa-d1c3-7553-9f75-3798b8d460b2 (author `admin`, at_ms 1796230271427). His turns "What do you recommend" (16:39:17Z) and "Proceed with your recommendations" (16:40:23Z) in the same session accept the limits and gates. Closes Q88. Design note v3 (`token-broker-design.md`).

## D340. #1412 gateway slice: a backend key read from the host CLI's credentials file and re-read when it changes; the gateway never refreshes or writes it; one more live run over 4h

**Decision.** Nano chose option A "Yes, re-read the CLI's file" on the #1412 card "Build the gateway slice so builders can use your login for long runs?". Its consequence: "New gateway key-from-file field that re-reads ~/.claude/.credentials.json; your logged-in CLI keeps it fresh. One more live run longer than 4h." This approves three 726-sandbox-design §11 items, and only these: (1) **public API:** a new gateway config field, a backend key read from a file and re-read when the file changes (shape in D341); (2) **credentials:** the gateway reads the host CLI's `~/.claude/.credentials.json` read-only and takes the access token from it; it never uses the refresh token and never writes the file, so the host CLI stays its only writer; (3) **one more live-token run** longer than 4 h (one token lifetime), to test the reload, after the field merges, with the spike's rules (loopback only, scratch dir removed afterwards, token never printed). It does not approve a gateway service or systemd unit on BaileyAi, deployment, or any other host write; those stay ask-first (§11). It settles the "reloadable key" and "token refresh" items the spike-result entry (D335) left for Nano: the refresh is the host CLI's, not the gateway's. S4's switch-over still waits for that run to pass. CI, review by `dottiusmaximus` and the merge rules still apply.
**Why.** Smallest change: one writer of Nano's login, no new dependency, and the spike showed the rest of the route works (the card's reason).
**Rejected.** B) The gateway refreshes with the refresh token and writes the credentials file itself: a second writer that can clash with the CLI's own refresh. C) Not yet: builders keep today's login (D166 as delivered by D251) until a later choice.
**Tag.** [stated] · remind-me: mem_9d9ed3054b4d483692ccc2b9998da3c3
**Key.** lel:1412:gateway-key-from-file
**Source.** Nano, tap on option 0 "Yes, re-read the CLI's file", decision card `cmsg_014AqbZs58L565hMV2pFkCX59yPLdABu6hNZb95aUunSwv` in the #1412 thread `cmsg_014AqbZs58L565hMV2pFkCX57R3gYoTVeeXhtbHkCNdLh1`; tap record `cmsg_014AqbZs58L565hMV2pFkCX5VZVLzvdJkGWCbnLyTvszi4`, 2026-12-02T00:32:47Z, `chosen_by` `user_017VLiNhKozoDrKfnzzxWqhg`, Nano's user id (the same id as D321's tap and his "can you connect and run it"). Card and tap record read here. Follows D321, D322 item 7, the spike-result entry (D335); 726-sandbox-design.md §9.5, §11. Open: what keeps the host file fresh during a long run (Q85).

## D341. #1412: `backendAuth.keyFile {path, jsonPointer}` on `ai` routes, stat-per-request reload, fail closed at startup, last good key at runtime, value never logged

**Decision.** The field D340 approved is built as:
1. **Shape.** A new `BackendAuth` variant in `agentgateway-config` `policy.rs`'s `one_of_enum!`: `backendAuth: { keyFile: { path: /home/<user>/.claude/.credentials.json, jsonPointer: /claudeAiOauth/accessToken } }`. `path` must be absolute; no `~` or env expansion. Every `BackendAuth` match handles it by name (ADR-0003). Unknown fields are refused.
2. **Extraction.** `jsonPointer` is RFC 6901, read with `serde_json::Value::pointer` (already a dependency of `agentgateway-llm`). Without `jsonPointer` the whole file, trimmed, is the key. The value must be a non-empty JSON string, trimmed; no other type is coerced.
3. **Reload.** On each request, `std::fs::metadata(path)` (following links, as D251's link needs); if `(mtime, len, inode)` differs from the last good read, re-read and re-extract, under a `Mutex` held only for that, then build `auth_headers` from the current key as today. Std only: no file watcher, no timer, no background thread. A provider 401 is passed to the caller unchanged and triggers no retry or re-read beyond the stat. The file is opened read-only.
4. **Failure.** At startup (route compile): a missing or unreadable file, invalid JSON, a pointer that matches nothing, a non-string or empty value is a config error naming the route, path, pointer and category; the route is not built (fail closed, as D107). At runtime: a failed re-read keeps the last good key, logs one `warn` per new file stamp (path and category only), and does not record the stamp, so the next request tries again. A stale key is the same login; the provider's 401 says when it has expired.
5. **`expiresAt`.** Not read. The gateway does not refresh or predict expiry.
6. **Scope.** `ai` backends only. The `host` backend (`agentgateway-proxy` `apply_backend_auth`) and the moderation guard (its own `backendAuth`, or borrowing a route key that is a `keyFile`) refuse `keyFile` with a config error; `mcp` targets take no `backendAuth`. A subscription token goes only to the route it was approved for.
7. **Secrecy.** The key and the file's contents are never logged, traced, put in an error, or shown by `Debug`/`Display` (a redacting wrapper); errors and warnings name path, pointer and category, with serde_json's line and column but never its message (which can quote values). `Serialize` writes `path` and `jsonPointer` only. Tests use a fixture token and assert it is absent from captured logs and error strings.
**Why.** Implementation detail inside Nano's choice. A variant reuses the existing one-of parsing and the exhaustive matches; a stat per request is microseconds against a model call and picks up the CLI's rewrite on the next call; failing closed at startup keeps D107's rule, and keeping the last good key at runtime rides out a CLI rewrite caught half-written.
**Rejected.** A separate top-level field beside `backendAuth` (two ways to set one credential). Re-reading only on a 401 (the failed request is lost, and retrying would resend the body). A notify watcher (a new dependency). Reading `expiresAt` to refresh early (that is option B). Enabling it on `host` and moderation now (not needed for the model route).
**Tag.** [default] · remind-me: mem_ce0f5188f7f447d0a5ebf267fda015b5
**Key.** lel:1412:key-file-build-spec
**Source.** let-em-loose-expert, 2026-12-02, answering the #1412 builder's spec questions. `agentgateway-config` `policy.rs` (`BackendAuth`, `one_of_enum!`), `agentgateway-llm` `lib.rs` (`LlmBackend.key`) and `provider.rs` (`auth_headers`), `agentgateway-proxy` `transform.rs`, `guard/moderation.rs`; gateway ADR-0003; D107, D251, D340.

## D342. #1412: an `ai` route that sets `anthropic-beta` appends the caller's features once each; no other caller header passes (PR #2068)

**Decision.** On an `ai` route whose `requestHeaderModifier` sets `anthropic-beta`, the caller's `anthropic-beta` values (all of them, comma-joined) are appended after the route's, trimmed, empty items dropped, each feature once. The route's features are always kept. Narrowed: no other caller header reaches the provider, and a route that does not set `anthropic-beta` sends none of the caller's. Built in PR #2068 (`agentgateway-llm` `merge_anthropic_beta`, unit tests and `tests/llm.rs`).
**Why.** Closes gap 2 of the spike-result entry (D335): `set` replaced the CLI's own features and 2 of its 3 calls got 400. Passing only this header, only where the route already sets it, fixes that without letting a jailed caller steer other provider headers. Gateway behaviour inside the approved route (D321), not ask-first.
**Rejected.** Forwarding all caller headers on `ai` routes. Always forwarding the caller's `anthropic-beta` even when the route doesn't set it.
**Tag.** [default] · remind-me: mem_6c3e808febc54b9d8d5a98523bbfc0ea
**Key.** lel:1412:anthropic-beta-merge
**Source.** let-em-loose-expert's earlier answer to the #1412 gateway slice, 2026-12-02, recorded as built in PR #2068 (commit 017518e6b); D321, the spike-result entry (D335).

## D343. #1456: how `lens seal` reads human drops, diff owners and paths, runs `collect` and writes the seed commit
**Decision.** Build detail inside D304 to D306 and D338.
1. **Human drops.** A human drop is the human channel's `ClaimDecision { Drop }`, which writes `ClaimDecided`, not a message. For each Survey claim, orch reads the existing host read `bbp why --task T --claim N` (`rusty_bbp` `history.rs` `claim_history`), which `rusty_orch lens why` already uses (D216). A dropped line claim counts as dropped by the human only if its last `Status` step has rule `Rule::Human { accept: false }` and no `Evidence` step follows it. `DropLine`, `Void`, `Choose` or any other rule is not the human's, and the seal blocks (C-R8). The seal report lists every line the human dropped. The human channel is an attestation (D119).
2. **Own diffs.** A diff's owner is the lowest-ArtId candidate artifact whose `diffs` list it. orch finds candidates by `get_artifact` on every ArtId from 1 up to the highest current-candidate ArtId among the accepted claims; an earlier owner can't have a higher id. It reads them with the seal's own role session after the claims settle, and accepts the R11 read charges. Ids that do not resolve are skipped; a forbidden read fails the seal closed.
3. **Diff paths.** For each accepted candidate, a temporary index (`GIT_INDEX_FILE` in the seal scratch dir) is read from the candidate's `base`. Its diffs are applied in order with `git apply --cached`, and each diff's paths are `git diff-tree -r --no-renames --name-only` between the trees before and after it. This is exactly what git changes, so both sides of every rename count, implicit renames included. A diff that does not apply fails the seal. The seal worktree's own index and files are untouched.
4. **`collect`** runs through D96's sandbox path (`rusty_sandbox`, no network, D97 time limits). `rusty_sandbox` needs the cwd inside a write root, so the seal tree is a write root, with `CARGO_TARGET_DIR`, `HOME` and `TMPDIR` in a scratch dir outside it. Read-only is enforced by a check, not by mount permissions: before the first run orch records `git status --porcelain=v1 -z --untracked-files=all --ignored` of the seal worktree, and fails the seal if it differs after any run. Protected-file hashes are taken after all runs and must equal the pre-run hashes.
5. **Seed commit.** `git commit-tree` on the seal tree, parent `baseline`, trailer `Seed-Task: <task>`, on a new `seed/<task>` branch. A branch that already has the same tree, parent and trailer is reused; any other existing branch is refused, never moved or forced. Output is JSON `{commit, digest, report}`.
6. **Slicing.** 5e lands the read plumbing and the seal command. Re-seed inheritance (D306) and the admission gate follow in later slices.
7. **Protected entries are regular files.** When hashing protected files, the seal fails closed on any protected entry whose `git ls-tree` mode is not `100644` or `100755` (symlinks, submodules), or whose canonical path leaves the tree. So a candidate cannot plant a protected link that makes a host-side read follow it out of the tree.
**Amended.** 2026-11-30, after Codex review on PR #2048 (comments 4745180220 and 4745180234): item 3 no longer uses `git apply --numstat -z`, which names only the new side of an implicit rename (a section whose `---`/`+++` paths differ without `rename from`), as the host's `protect.rs::patch_paths` with `old_sides` already handles. Item 7 is added.
**Why.** It uses only reads orch already has. A later evidence message may have reopened the claim, so the drop check fails closed. `claim_history` already labels each drop with its rule from the log: a drop decided in the same human command is `Rule::Human`, otherwise the drop line. So orch reads the cause the host derives instead of guessing it, with no new host surface. `git apply` matches the host's own reading of diff paths. D96 already approved orch's sandboxed runs. `rusty_sandbox` refuses a cwd outside its write roots, and test listing must run in the tree; a before-and-after status and hash check keeps the tree unchanged in effect. A seed branch is never rewritten.
**Rejected.** Reading `decision` messages through `read`: `Body::Decision` settles only `request_decision` gates and never drops a claim, so it cannot tell a human drop from the drop line. A config value or host output for the human principal. Taking owners only from each claim history's `Candidate` steps, which misses earlier candidates on other claims. Owner taken only from current candidates, which can count one claim's tests as another's. A new host command for seal input (ask-first; not needed for 5e). A hand-written patch parser. A read-only mount of the seal tree, which `rusty_sandbox` cannot run `collect` in. Moving or force-updating an existing `seed/<task>` branch. `git apply --numstat -z` for diff paths (misses implicit-rename sources). Parsing patch headers by hand. Following symlinks or submodules among protected entries.
**Tag.** [default] · remind-me: mem_e221e83cec4b4752bd75eea562abbd8b
**Key.** lel:1456:seal-shell-reads
**Source.** let-em-loose-expert, 2026-11-30, #1456 slice 5e questions. Addendum C-R8 and § Protected test paths; D96, D97, D119, D216, D304-D306. Items 1 and 2 amended 2026-11-30 after the builder found `state.human` and older candidates unreachable through orch's reads. Item 1 re-amended 2026-11-30 after the builder found that human drops are `ClaimDecided` events (`rusty_bbp` `claims_engine.rs` `decide`), not `decision` messages; `history.rs` `Rule::Human`, D216. Item 4 amended 2026-11-30 after the builder found `SandboxSpec::new` needs the cwd inside a write root.

## D344. #1456: the design-builder admission gate applies only when Survey is configured, and `--base` must equal the pinned baseline

**Decision.** Build detail inside D304 and D338.
1. **Scope.** The gate in `rusty_orch builder` applies only when the lens config has a `survey` entry, and only to builders on claims outside the `tests` domain.
2. **Checks, in order, all failing as `intent_unsealed`:**
   - the real task's baseline from `bbp profile-set` (D339); none fails;
   - that commit's `Seed-Task:` trailer; none fails;
   - the seed task's seal, recomputed with `lens seal`'s own code, writing no commit;
   - the baseline commit's tree must equal the recomputed seal tree, and its single parent the seal's baseline;
   - the real task's current brief must match the sealed intent: the same sha256, or the same ordered line keys; otherwise the refusal lists the added and removed `<section>/<text>` keys.
   The recompute re-runs `collect`, so it also re-checks the full listing.
3. **`--base`.** With the gate on, a builder whose `--base` does not resolve to the pinned baseline is refused.
4. **Closed seed tasks.** Role sessions cannot read an ended task (`claims_engine::check_credential`), so the gate fails closed once a seed task is closed. Seed tasks stay open; there is no new read path.
**Why.** Survey, and with it the seed task and seal, is optional by config (D299). Without it no task can be sealed, so applying the gate everywhere would refuse every ordinary #600/#1318 builder run. Checking `--base` against the pinned baseline keeps the checked commit and the built commit the same.
**Rejected.** Applying the gate to every task. Keying it on `protected` covering `tests/frozen/**`, which a hand-frozen #600 suite could match without a seed task. Trusting `--base` unchecked. A new host read path for closed seed tasks (ask-first; not needed while seed tasks stay open).
**Tag.** [default] · remind-me: mem_26c257fa64054e9c934162d8ba3a2de0
**Key.** lel:1456:admission-gate-scope
**Source.** let-em-loose-expert, 2026-11-30, #1456 slice 5f questions. Design §5, D299, D304, D338, D339; `rusty_bbp` `claims_engine.rs` `check_credential`.

## D354. #1412 over-4h live run: keyFile reload worked live; in this run the host file changed about 17 min after expiry, with 401s seen in between, so S4's switch-over waits for Q85

**Decision.** The one live-token run longer than 4 h that D340 approved (item 3) has a result, as reported by the session that ran it:
1. **First attempt (no result).** Started 2026-12-02T19:18Z from PR #2069's head befa9ab after Nano's "go". Its first probe passed; its logs were in tmpfs `/tmp` and were lost when `ai` rebooted on 2026-12-03T19:08Z. Nothing else is known. Later live runs keep their logs on persistent disk until they have been read.
2. **Rerun.** On Nano's choice "Yes, rerun it now". Build: main e6e377575 (includes #2069 and its Windows fix d26571868). Route: D335's route with `backendAuth.keyFile {path: <home>/.claude/.credentials.json, jsonPointer: /claudeAiOauth/accessToken}` (D341), bound to 127.0.0.1:18412. Client: Claude CLI with a scratch `CLAUDE_CONFIG_DIR` and a placeholder token. 68 probes `claude -p "say ok"`, one every 10 minutes, 2026-12-04T01:15:54Z to 12:24:35Z (extended from 42 to cross the token's expiry at 09:07:16Z). No reboot.
3. **Timeline.** Probes 1–48 (to 08:57:55Z) passed on one file (one inode, `expiresAt` 09:07:16Z). Probe 49 (09:10:53Z): exit 1, "401 OAuth access token has expired". Probe 50 (09:23:53Z): timed out (exit 124). At 09:24:27Z the file was rewritten (new inode, `expiresAt` 17:24:27Z) by something on the host. It was not the probes, whose config dir is scratch. Nano had been asked not to use Claude Code on `ai` until 10:00Z, and a Remote Control host serving his home directory was running, so that host is the likely refresher; this is unproven. Probes 51–68 (09:33:55Z to 12:24:35Z) passed on the new token with no gateway restart. Summary: passed 66, failed 2, two distinct `expiresAt` values.
4. **Logs.** The gateway log has no `keyFile` warning, 21 `warn` lines "provider returned an error provider=openai status=401" (09:07:55–09:10:53Z and 09:20:53–09:23:26Z), 66 completed requests and a clean shutdown. No token in either log (`sk-ant` count 0). Logs removed afterwards.

**Findings.** (1) **Reload works live.** The gateway picked up a rewritten file with a new inode on the next request, without a restart, as D341 item 3 specifies. Gap 5 of D335 is closed in practice, not only in tests. (2) **Q85: in this run, no refresh before expiry.** In this one run the file did not change before the recorded expiry (09:07:16Z); it changed about 17 minutes after it (09:24:27Z), with nobody using the host CLI, by a process that is not identified. In that interval probe 49 got a 401 and probe 50 timed out, and the gateway logged 401s in two bursts, 09:07:55–09:10:53Z and 09:20:53–09:23:26Z. One run does not show a continuous outage, how long the interval would be at other expiries, or what triggers the refresh. It does show that nothing seen here refreshed the file ahead of expiry, so a refresh that depends on whatever else happens to run on the host (Q85 option a) is not shown to be something S4 can rely on.

**Sequencing (S4).** The run passes as a test of the reload (D340 item 3). It does not show that "token refresh" in D335's sequencing holds for unattended builder runs: in this run the file changed only after expiry, by an unidentified process, and requests failed in between. So **S4's switch-over still waits**: orch does not point builders at the gateway and D166's read-only `~/.claude` root (D251) stays until Nano answers Q85 and its answer is in place. S4's orch-side `net` writing and CLI wiring may still be built and tested behind the current path (D335). The options for Q85 and which of them are ask-first under 726-sandbox-design §11 are in Q85 (handoff/OPEN_QUESTIONS.md). No §11 item is approved here, and this entry approves no further live-token run.

**Why.** D340 says S4's switch-over waits for this run to pass, and D335 lists token refresh as a condition alongside the reload. In this run, requests after the recorded expiry failed until the file changed about 17 minutes later (probe 49 a 401, probe 50 a timeout despite the CLI's own retries), and the process that changed it is not identified. A builder run crossing an expiry could fail the same way; one run cannot say how often or for how long. D166's path works today, so holding the switch-over costs nothing and is reversible.

**Rejected.** a) Declare the run a full pass and switch over now, accepting failed requests around expiry: that is Nano's call on how builder runs behave (Q85 option a), not an implementation detail. b) Treat the unknown refresher (likely the Remote Control host) as the mechanism: unproven, and in this run the file changed only after expiry. c) Have the gateway use the refresh token or write the file: reverses D340 [stated] (rejected option B there).

**Tag.** [default] · remind-me: mem_9f72119be4b44454a271ad8cb83e3746. The result is agent-reported, not Nano's words.
**Key.** lel:1412:long-run-result
**Source.** Remote Control session on BaileyAi ("ai"), its report relayed by the caller and recorded by let-em-loose-expert, 2026-12-04. The run was approved by D340 (Nano's tap, card `cmsg_014AqbZs58L565hMV2pFkCX59yPLdABu6hNZb95aUunSwv`); Nano's "go", thread message `cmsg_014AqbZs58L565hMV2pFkCX5L9ZvKFTb4DRaAGYhu4qgTc`, 2026-12-02T19:15Z; the rerun chosen as "Yes, rerun it now" on decision card `cmsg_014AqbZs58L565hMV2pFkCX5Qbn4GTLzyBmLf9SqtP8EZz`, 2026-12-04T01:13:41Z, actor `user_017VLiNhKozoDrKfnzzxWqhg` (Nano's user id, as in D340's tap). These references were relayed by the caller and not read here. Caller fact memories `mem_4ae38d8ccda2402db80355f0b6adcbbb` and `mem_80ac12a4b454414ba5c226a4ae054d43`. D335, D340, D341, D166, D251; Q85; 726-sandbox-design.md §9.5, §11.

## D355. #1412 Q85: a user timer on BaileyAi runs Nano's host `claude` CLI shortly before the login expires so it refreshes ahead of time; approves that timer and its quota only

**Decision.** Nano chose option 0 "Host refresher on ai" on the #1412 card "How should your login stay fresh during long builder runs?". Its consequence: "A small timer on ai runs your claude CLI shortly before the login expires, so it refreshes ahead of time. Adds a timer on ai and uses a little quota." This answers Q85 and approves these 726-sandbox-design §11 items, and only these:
1. **Host write on BaileyAi:** one user-level timer and its oneshot service under Nano's own account (unit files in `~/.config/systemd/user/`, the script in `~/.local/bin/`), built as D356 and installed on `ai` after its PR merges. No root, nothing under `/etc` or `/srv`.
2. **Running the host `claude` CLI from that timer**, with the CLI's own config dir (`~/.claude`), so the CLI refreshes its own login. This includes the small subscription quota those calls use, within the spec's limits (a minimal prompt on the smallest model, only near expiry).

The host CLI stays the only writer of `~/.claude/.credentials.json` (D340). The timer never reads, prints or writes the access or refresh token. The gateway still never refreshes or writes the file (D340, D341 item 5).

**Stays ask-first (§11 and the ask-first list):** the gateway service or systemd unit on `ai` and deploying the gateway (D335, D340); any root or system-level change on `ai`, such as `loginctl enable-linger` if lingering is off, `/srv/lel/`, the signing key file, or anything in `/etc`; the gateway using the refresh token or writing the file (that would reverse D340 [stated]); any further live-token gateway run (D340 approved one, and D354 used it); any change to the CLI's login itself (`claude auth login`/`logout`, `setup-token`); and widening the timer's calls beyond the spec (a larger model, a longer prompt, running more often, or running outside the near-expiry window). CI, review by `dottiusmaximus` and the merge rules still apply.

**Why.** It is the only option that refreshes before expiry without relying on an unidentified process, and it keeps one writer of the login (the card's reason). Whether it actually refreshes before expiry is not yet verified live; D356 item 10(a) checks that. D354 showed that in one run nothing refreshed the file before expiry.
**Rejected.** b) "Gateway waits on a 401": it only helps if something still refreshes the file, and a hold as long as D354's interval (about 17 min) would outlast the CLI's timeout. c) "Accept the gap": builder runs that cross an expiry fail for the interval. Not offered: the gateway refreshing or writing the file (D340).
**Tag.** [stated] · remind-me: mem_6bbc2ee8329c4f7f9384bb3cc0634739
**Key.** lel:1412:host-refresher
**Source.** Nano, tap on option 0 "Host refresher on ai", decision card `cmsg_014AqbZs58L565hMV2pFkCX55MP8F6Cx71rdBg6ZfP41XE` in the #1412 thread `cmsg_014AqbZs58L565hMV2pFkCX57R3gYoTVeeXhtbHkCNdLh1`; tap record `cmsg_014AqbZs58L565hMV2pFkCX5X8wd3z98YHmAtocZxVyFPX`, 2026-12-04T14:10:51Z, `chosen_by` `user_017VLiNhKozoDrKfnzzxWqhg`, Nano's user id (the same id as the D321 and D340 taps). Card and tap record read here. The caller's memory was checked against them and reused. Closes Q85; follows D340, D341, D354; 726-sandbox-design.md §9.5, §11.

## D356. #1412: the refresher is a `systemd --user` timer and oneshot in `rusty_agent_gateway/deploy/`, gated on `expiresAt` (10 min), checked by `expiresAt` advancing; S4 waits for one refresh before expiry and the gateway-deployment yes

**Decision.** D355 is built as follows:
1. **Files and location.** `crates/apps/rusty_agent_gateway/deploy/`, a new directory: `claude-login-refresh.sh`, `claude-login-refresh.service`, `claude-login-refresh.timer`, `README.md` (install, check, remove) and `claude-login-refresh.test.sh`. The test file uses a fake `claude` and synthetic credentials only, with no network, no real login and no systemd. It covers no login, unreadable JSON, far from expiry, success, no refresh, five attempts, exhausted, stays exhausted, and a new `expiresAt` resetting the budget. It also covers untrusted counter files: empty, garbage, a single number, `12 x` and `-1 3`. Further cases: an unreadable counter file (skipped when the test runs as root), a valid count for an older expiry (starts at 0), and a state dir that can't be written (no call). This follows the repo's convention for host units beside the app they serve: `crates/apps/rusty_mill_board/deploy/` and `crates/apps/rusty_tick/deploy/` (each has a backup `.timer` + oneshot `.service` + script + README), `crates/apps/rusty_fedora_agent/deploy/`. There is no top-level `deploy/`, `ops/` or `scripts/` for host units. The refresher keeps the gateway's `keyFile` route (D341) fresh, so it goes beside the gateway. Each file's header comment says what it is and points to the README, as `mill-board-backup.service` does.
2. **Unit type.** A `systemd --user` timer and a `Type=oneshot` service under Nano's account; no root, no `User=`, nothing system-wide. The service sets `UnsetEnvironment=CLAUDE_CONFIG_DIR ANTHROPIC_BASE_URL ANTHROPIC_AUTH_TOKEN ANTHROPIC_API_KEY`, so the CLI uses its own login and talks to Anthropic directly, never to the gateway or a scratch dir. It also sets `Environment=PATH=%h/.local/bin:/usr/local/bin:/usr/bin`, `WorkingDirectory=%S/claude-login-refresh` with `StateDirectory=claude-login-refresh`. That dir holds only the attempts file (item 6a), so no project `CLAUDE.md` or settings load, `TimeoutStartSec=150`, `NoNewPrivileges=true` and `Nice=10`. systemd never starts a oneshot twice at once, so there is no overlap.
3. **Cadence.** `OnBootSec=2min`, `OnUnitActiveSec=2min`, `AccuracySec=15s`; no `Persistent=` (a monotonic timer). Most ticks read one number and exit.
4. **"Near expiry".** The script reads only `claudeAiOauth.expiresAt` (epoch milliseconds) from `~/.claude/.credentials.json`, using `python3 -I` that prints only that integer. It never reads `accessToken` or `refreshToken`, and never `refreshTokenExpiresAt`. Margin: **10 minutes**. If more than 600 s remain, it exits 0 and runs nothing. If 600 s or less remain, or the token has already expired, it runs the CLI (item 5).
5. **The command.** The host CLI with its default config dir:
   `timeout 120 claude -p ok --model haiku --tools "" --strict-mcp-config --disable-slash-commands --no-session-persistence >/dev/null 2>&1`
   This is one short prompt on the smallest model, with no tools, no MCP servers, no skills and no saved session. The CLI checks its own login before the call and refreshes and rewrites the file itself. Never `--bare`: it skips OAuth entirely. Never `claude auth login`/`logout`/`setup-token`. The script never writes, copies, moves or locks the credentials file.
6. **Check.** After the command the script re-reads `expiresAt`. If it advanced, it logs `refreshed` with the old and new expiry times and exits 0. If it is unchanged, it logs `not refreshed` with the CLI's exit code and the attempt number, and exits 1; the next tick may try again, within item 6a's budget. Whether this call makes the CLI refresh before expiry is **not verified live**. The CLI's own refresh window is unknown: if it is shorter than the margin, early attempts change nothing, and if the CLI refreshes only after expiry, no attempt before expiry helps. Item 10(a)'s check is how either case shows up. Nothing in this entry claims the refresher closes the gap until that check passes.
6a. **Attempt budget.** Each `expiresAt` value gets at most `CLAUDE_LOGIN_REFRESH_MAX_ATTEMPTS` calls (default **5**). The count is kept in `$STATE_DIRECTORY/attempts` (`~/.local/state/claude-login-refresh/attempts`) as one line, `<expiresAt> <count>`, so it survives restarts and reboots. The script raises the count and writes it atomically (temp file plus `mv`) **before** it calls the CLI, so a call that times out or is killed still counts. No counter file means 0 attempts, and so does a valid `<expiresAt> <count>` line for a different `expiresAt`. A counter file that exists but is unreadable, empty or malformed is untrusted. The script logs `untrusted state` and exits 1 without calling `claude` on every tick until someone removes the file, so it fails closed. If the state dir can't be written, the script stops before any call (`set -e`). A refresh (`expiresAt` advanced) deletes the file. Once the count is spent, every tick logs `exhausted` and exits 1 without calling `claude`, until `expiresAt` changes (for example after Nano runs `claude` by hand); a new `expiresAt` gets a fresh budget. So the timer can never call `claude` every 2 minutes indefinitely: at most 5 calls for each login value.
7. **Logging.** stdout goes to the user journal (`journalctl --user -u claude-login-refresh`). Lines carry only: UTC times, seconds remaining, the action (`skip`, `run`, `refreshed`, `not refreshed`, `exhausted`, `untrusted state`, `no login`), the CLI's exit code, the attempt number, and `expiresAt` itself (an expiry time, not a secret). The CLI's own stdout and stderr are discarded, never logged. The script never echoes the file or any field but `expiresAt`, and it does not use `set -x`.
8. **Logged out or offline.** No file, invalid JSON, or no numeric `claudeAiOauth.expiresAt`: log `no login`, exit 0, and do not run the CLI. Offline, a refresh-token failure, or a timeout: the CLI exits non-zero or `timeout` returns 124, so the script logs `not refreshed` and exits 1. The next ticks retry until the budget is spent (item 6a), then log `exhausted`. A failed auth or network call is not expected to make a model call, but each attempt still counts. Nano's own CLI use, or anything else that refreshes the file, simply shows up as a later `expiresAt`. The timer goes back to skipping, and the budget resets. Recovering a logged-out CLI is Nano's own `claude auth login`; the timer never does it.
9. **Install, check, remove (README).** Install by hand on `ai`, after the PR merges, from a checkout of `main`:
   - `install -Dm755 claude-login-refresh.sh ~/.local/bin/claude-login-refresh`
   - `install -Dm644 claude-login-refresh.service claude-login-refresh.timer -t ~/.config/systemd/user/`
   - `systemctl --user daemon-reload && systemctl --user enable --now claude-login-refresh.timer`

   First check, read-only: `loginctl show-user "$USER" -p Linger`. If it is not `Linger=yes`, the timer runs only while Nano is logged in. Stop and ask him, because enabling linger is a system change and stays ask-first (D355).
   Test before installing: `bash claude-login-refresh.test.sh` (offline, no real login). Remove: `systemctl --user disable --now claude-login-refresh.timer`, then delete those three installed files and `~/.local/state/claude-login-refresh/`, and run `systemctl --user daemon-reload`. Nothing else on the host changes, and the credentials file is not touched.
10. **S4 gate.** The timer alone does not release S4's switch-over. Two things still gate it:
    - **(a) Observed refresh.** After install, the journal must show at least one `refreshed` line logged before the old `expiresAt`, with no `not refreshed` line left unresolved at that expiry and **no `exhausted` line for that `expiresAt`**. An `exhausted` line means the budget ran out without a refresh, so the gate fails even if the file changed later (for example after Nano ran `claude` by hand, or through the unidentified process from D354). Reading the journal across one expiry is enough: no gateway and no live-token run are needed. The result is recorded here (agent-reported). If the refresh lands only after expiry, or the window ends `exhausted`, the switch-over does not proceed and the expert asks Nano. Until then the refresher's effect is unverified.
    - **(b) Gateway deployment.** Pointing builders at the gateway needs the gateway running as a service on `ai`. That is §11 deployment and a host write, which D335 and D340 left ask-first, so it needs Nano's own yes.

    S4's orch-side `net` wiring may still be built and tested behind the current path (D335, D354). D166's read-only `~/.claude` root (D251) stays until (a) and (b) both hold.
    → 2026-12-05: (a) met, agent-reported: on `ai` the journal logged `refreshed: 246s were left` at 2026-12-05T04:01:28Z, before the old expiry 04:05:31Z (new `expiresAt` 12:01:26Z); attempts 1 and 2, at 506 s and 376 s left, ran `claude` with exit 0 but did not refresh; no `exhausted` line (remind-me mem_da518d84732746d8a164e1e94e10e683; Remote Control read-only check relayed by the #1412 builder). (b) answered yes by Nano the same day: D362, which also says what still remains before D166's root goes.

**Why.** Implementation detail inside Nano's choice: the smallest fail-safe form. A user unit needs no root. Gating on `expiresAt` plus the attempt budget caps quota at 5 tiny calls per login value (a token lasts about 4 h), even when calls fail or don't refresh. Counting before each call keeps the cap true across crashes and timeouts. Checking that `expiresAt` advanced catches a refresh that did not happen, instead of trusting the exit code. The CLI stays the only writer (D340). The location matches the repo's existing host units.
**Rejected.** A system unit or cron entry (needs root, or is a less visible host change). Running every tick regardless of expiry (spends quota for nothing). `claude auth status` as the trigger (not shown to refresh the token; can be revisited if it is shown). Reading the access token to probe it (puts the secret in the script). A scratch `CLAUDE_CONFIG_DIR` (it holds no login, so it cannot refresh the real one). `--bare` (skips OAuth). Parsing JSON with `jq` (may not be installed on `ai`). Writing or locking the file from the script (a second writer, against D340). Unlimited retries for one `expiresAt` (PR #2087 review: a failing or non-refreshing call would repeat every 2 minutes). Keeping the count in memory or `/tmp` (lost on restart or reboot, which resets the cap).
**Tag.** [default] · remind-me: mem_ea01a2a61d8c471ba29361a223a7f52b
**Key.** lel:1412:host-refresher-spec
**Source.** let-em-loose-expert, 2026-12-04, answering the #1412 builder's request for the refresher spec. Sources: D355, D340, D341, D354, D335, D166, D251; 726-sandbox-design.md §11; `crates/apps/rusty_mill_board/deploy/mill-board-backup.{timer,service}` and `crates/apps/rusty_tick/deploy/` (unit convention); the Claude CLI 2.1.336's `--help` (flags; `--bare` never reads OAuth). The CLI's internal refresh window was not confirmed, which is why item 6 checks that `expiresAt` advanced. Amended 2026-12-04 from the as-built fix after review on PR #2087 (head b845da2 plus working-tree change), relayed by the coordinator: item 6a's attempt budget, the test file, and no claim of live effectiveness. Amended again from the as-built fix for Codex's P2 on PR #2087 (on 5534f4974): an untrusted counter file fails closed. The review comment is under the shared `baileyrd` login: a pointer only, not attributed to Nano.

## D357. #1570 orchestrator dismiss: archive fields, builder block only, no switch, archive before release

**Decision.** Implementation defaults for the orchestrator dismiss slice of #1570, inside D160 (1571 design, lifecycle step 3: "orch revokes every recorded credential, then dismisses") and D339. Which session end states trigger the dismiss is escalated to Nano and not decided here.
1. **Fields.** orch's `ArchiveBlock` (0x31) sends `card` = the builder block's Launch meta card string (`<task>/<claim>/<n>`, `orch-bbp` `mux.rs`), `label` = the builder session's end state (`stored`, `failed` or `aborted`; a thumbs good/bad label is #1570's later label slice), and `why` = a short fixed orch line plus the candidate artifact id when stored (at most 256 bytes, no control characters, the mux's `check_text`). No evidence links: 0x31 has no field for them, and adding one is a wire change (owner gate).
2. **Blocks.** Only the builder block is archived. The display-only `acp.log` viewer (D104 item 4, D187) is closed: `acp.log` stays on disk under `builders/<claim>/<n>/`, and the remind-me export slice (owner gate) decides whether it travels with the record.
3. **No switch.** No config key. Dismiss runs when the mux grants `Features::ARCHIVE` (bit 54) and keeps a state directory; otherwise the block stays held, as today.
4. **Order and failure.** Archive after the cgroup is confirmed empty and the program has exited, and before `own.finish()`; never after `release` (the mux refuses archive on a released or running block, `state.rs` `archive_block`). A refused archive closes nothing: the block stays held for a human (mux-hosted-agents-design.md §2, "held until orch or Nano closes it"), and the refusal is a session note that does not change the verdict (D353).
**Why.** Matching the Launch meta keeps `archive-list` by card consistent with the block's own metadata. The end state and candidate id need no wire change. Closing the viewer loses nothing, since its source file is kept. No switch keeps dismiss enforced, as Nano asked (mem_2faddab4), with the mux's feature grant as the natural off state. Dismiss means archived, not deleted (AGENT-ARCHIVE.md), so no path closes the builder block without a record.
**Rejected.** The Mill Board card number as `card` (the builder path knows only the BBP claim). A new evidence-links field (wire change). Archiving the viewer too (a second record per run, a copy of a file that is already kept). A config switch. Falling back to close when archive fails.
**Tag.** [default] · remind-me: mem_74e597f255e44af5a17440aac85ea1a4
**Key.** lel:1570:orch-dismiss-fields
**Source.** Caller question from the #1570 orchestrator-dismiss builder, 2026-12-04; mux DECISIONS 2026-11-24 (C84 slice 1); `rusty_mux` server `state.rs` `archive_block`; `orch-bbp` `mux.rs` `Launch.meta`, `viewer`; `rusty_orch` `builder/live.rs` `release`; `orch-bbp` `builder.rs` `stop`/`settle`; 1571-launch-profiles-design.md; D104, D160, D187, D339, D353.

## D358. #1417 design defaults: principal, test home, "closed epoch"

**Decision.** Inside the #1417 design draft (`1417-tool-agents-mcp-design.md`, pending Nano's approval, D25):
1. **Principal.** A gateway `bbp` session's BBP principal is the token's `lel.lens`, as for lenses today (orch-lens `config.rs`: `Lens.id` is the BBP role and principal; D54). No new token claim. A session gets the `bbp` target only when its lens policy file name equals its assigned BBP seat. Builder tokens carry the policy name (D232 item 3, e.g. `builder-rust`) while the builder seat is `claude-builder` (D189 item 6), so builders get no `bbp` target in #1417 (candidates still reach BBP as D188 says). Two sessions of one lens count as one author, by design: authors are distinct principals (addendum, Q2), claims verbs are turnless (C-R1), and D347 keys on `Card.author`.
2. **Test home.** The end-to-end test lives in `crates/apps/rusty_bbp_host/tests/`: the real `bbp` through `CARGO_BIN_EXE_bbp`, the gateway in-process through an in-workspace dev-dependency on `agentgateway`, and a test JWKS minted with the workspace `jsonwebtoken`. No orch or `orch-token` dependency.
3. **"Closed epoch".** The card's refusal test covers a closed or cancelled task (`bad_credential`, C-R1) and a paused or escalated task (`wrong_state`, C-R2). Evidence on a settled claim is recorded, not refused (addendum § Evidence after settlement, C-R4), and epoch fencing exists only on the host's or human's `claim_acting` (C-R9, CL-43), which no agent verb reaches.
**Why.** Each reuses an existing contract and adds no token claim, schema or runtime dependency, so it is the most reversible choice. A test in rusty_orch would couple orch and the gateway, which D102 keeps apart.
**Rejected.** A new `lel.principal` claim before any session needs a principal other than its lens. A test in rusty_orch or with an `orch-token` dependency. Inventing an epoch refusal BBP doesn't have.
**Tag.** [default] · remind-me: mem_11911ebc8a10453598685a94134c19c8
**Key.** lel:1417:mcp-design-defaults
**Source.** let-em-loose-expert, 2026-12-04, #1417 design questions Q1, Q6, Q7. Addendum C-R1, C-R2, C-R4, C-R9; D54, D102, D188, D189, D232, D347.

## D359. #1417 tool-agents-over-MCP design approved (O1 a, O2 a)

**Decision.** Nano approved the #1417 design, `1417-tool-agents-mcp-design.md` §1–§6 (PR #2093), so D25 is satisfied for #1417, with these answers to its §7 questions:
1. **O1 a.** `bbp mcp` takes a new `BBP_CLAIM` env, set from `{{jwt.lel.claim}}`. `post` and `put_artifact` on any other claim are refused; reads stay task-wide. This approves that addition to the bbp launcher contract (the ask-first item O1 named).
2. **O2 a.** Tool-using critics are a new session kind beside the one-shot lenses. Existing lenses are unchanged, and D8 and D54 stand. This settles the point D104 item 8 deferred, for this case.

Not approved here: deploying on BaileyAi, and giving the gateway read access to the BBP master (design §7, 726 §11). Each waits for Nano by name. The build follows design §5 and the usual review and merge rules.
**Why.** O1 a enforces D101's claim-scoped token on BBP writes, which nothing enforced before. O2 a delivers D60 without reworking lenses that already run.
**Rejected.** O1 b (no pin in v0; `lel.claim` audit only). O1 c (gateway checks tool arguments, a new gateway policy feature). O2 b (move existing lenses to jailed gateway sessions; reopens D8, D54). O2 c (test agent only, no critics yet).
**Tag.** [stated] · remind-me: mem_391cda4c4df64ab2abd00ff9ff5b5965
**Key.** lel:1417:design-approved
**Source.** Nano tapped option 0, "Approve, O1 a + O2 a", on hearthbot decision card cmsg_01WgyiM31RsSnZTgNuPX2VE4AxsKaNfmo8iV7jCoMsRgs6 ("Approve the #1417 tool-agents-over-MCP design, and with which answers?"), recorded as a user choice at 2026-12-04T16:16:08Z (message cmsg_01WgyiM31RsSnZTgNuPX2VE4AEcJowt82aZEFAZ8rGuijA), thread cmsg_01WgyiM31RsSnZTgNuPX2VE4KqavJjZQSewKS6f3VK79sW. Option text: "Writes pinned to the token's claim via a new BBP_CLAIM env; tool-using critics become a new session kind beside one-shot lenses. Build PR starts." Confirms D25 for #1417; settles D104 item 8 for tool-using critics; builds on D358, D60, D101.

## D360. #1417 gateway e2e test: base stdio child on the test's own task

**Decision.** In #1417 slice 2's gateway e2e test, the per_session `bbp` target's base `stdio` command (which the gateway dials at startup and which answers every `tools/list` from the shared child, agentgateway-mcp `target.rs`) is plain `bbp mcp` with `BBP_DIR`/`BBP_TASK` pointing at a claims task the test creates, under a principal with no assigned seat. It holds no session credential, so any call it received would be refused `bad_credential`. Calls go through the D226 `session` launch as the design says. Test fixture only: no change to `bbp mcp` or the bbp launcher contract. The production base child (a `BBP_CATALOGUE=claims` catalogue-only mode, or a standing task) is open and escalated to Nano: a launcher env addition is ask-first, as design §7 O1 framed `BBP_CLAIM`.
**Why.** Uses the approved design's plain `bbp mcp` base with no new contract surface; reversible; keeps the ask-first item behind Nano.
**Rejected.** Adding `BBP_CATALOGUE` in slice 2 without Nano's approval (bbp launcher contract addition, ask-first). A stub MCP server in the test (would not test that `bbp mcp` lists the claims tools).
**Tag.** [default] · remind-me: mem_74ee922f349440d9b825768dff730a09
**Key.** lel:1417:gateway-test-base-child
**Source.** let-em-loose-expert, 2026-12-04, #1417 slice 2 build question (gateway base child). Builds on D359, D358, D226.

## D361. #596 Phase A results go in `596-phase-a-result.md`, one section per run; run 1 (toy) keeps Phase A open

**Decision.** Phase A shadow results are recorded in `docs/projects/let-em-loose/596-phase-a-result.md`, one section per run: host, main commit, task, flags, passes, model calls, spend, claim count, and the raw `rusty_orch lens shadow` JSON. Run 1 (run 2026-12-04 21:02 to about 21:24Z, recorded 2026-12-05; BaileyAi, main 334290cc3, #1166 smoke toy task phase-a-2, `--policy event --shadow value:3`; 7 passes, Quiet, 22 calls, $0, about 5 claims) reported 24 rounds, differ 0, reordered 2, value p50 600, p80 800, max 1200. Until OPEN_QUESTIONS Q89 is answered: Phase A stays open, #708's `TRIGGER.min_value` stays `None` (irreversible claims only, D75), and the D307 weights stay unchanged and unfrozen. Setting `min_value` and freezing the weights each get their own row when they happen.
**Why.** With about 5 claims and a shadow width of 3, the value policy picks nearly every eligible claim, so zero divergence says little, and a p80 over a handful of values is not the distribution D75 Q1 meant. The design (§4) gives Phase A no size or stopping rule, so how much is enough is open (D48); the interim changes no behaviour.
**Rejected.** a) Declare Phase A complete and freeze `min_value` = 800 now: it sets #708's trigger from a toy run. b) A new decision file per run: one result file keeps the runs comparable.
**Tag.** [default] · remind-me: mem_444cd17900624c5bb4e948a1e407cc6d
**Key.** lel:596:phase-a-record
**Source.** Caller's Phase A run report, answered by let-em-loose-expert 2026-12-05. `596-value-scheduling-design.md` §4; D36, D75 Q1, D307, D325, D326; `crates/apps/rusty_orch/crates/rusty_orch/src/lens/hunts.rs` (`TRIGGER`). The result is agent-reported, not Nano's words.

## D362. #1412 S4 gate (b): the gateway runs as a loopback-only `systemd --user` service on BaileyAi with the `keyFile` login, admitting only orch-minted builder tokens; the signing-key host write approved 2026-12-06; rollout gated on orch's revoked list; D356 gate (a) met

**Decision.** Nano chose option A, "Yes, run it as a service", on the #1412 card "Run the gateway as a service on ai, so S4 can use the live login?". The option's consequence read: "I add a user service for the gateway on ai using the keyFile login, and then wire S4 to it. Nothing is exposed beyond localhost." This is the §11 deployment and BaileyAi host-write yes that D335, D340 and D356 item 10(b) left ask-first, for this one service: its user unit, its config and its loopback bind. It does not cover the orch signing key file (726-sandbox-design §11 lists it as a separate host write; see item 8). With D356 item 10(a) met (recorded in D356), the two gates D356 named hold, but rollout now also waits for item 8 (item 9). Scope, as the #1412 builder planned it and the expert checked it against the pack (the build shape is [default]; Nano's words are the card text above). Amended 2026-12-06 after review comment 7453750347 on PR #2115, to match the source that landed at dbed18d35: items 4, 5, 7, 8 and 9. Amended again 2026-12-06 after Codex review comment 4815722497 on PR #2115 (the route ignored orch's revoked list): items 3, 7 and 9 now include the revoked list.
1. **Files.** In `crates/apps/rusty_agent_gateway/deploy/`, beside the refresher (D356 item 1): `rusty-agent-gateway.service`, a config template `claude-gateway.yaml`, and README sections for install, check and remove. Each file's header comment says what it is and points to the README.
2. **Unit.** A `systemd --user` service under Nano's account; no root, no `User=`, nothing system-wide. `ExecStart=%h/.local/bin/agentgateway --host 127.0.0.1 --file %h/.config/rusty-agent-gateway/claude.yaml`, `Restart=on-failure`, `NoNewPrivileges=true`. `--host 127.0.0.1` is load-bearing: the binary's default is `0.0.0.0` (`crates/agentgateway/src/main.rs`).
3. **Config.** One bind, port 18412, one route: exact path `/v1/messages`, an `ai` backend with provider `openAI` and `hostOverride: https://api.anthropic.com` (the D335 route), `backendAuth.keyFile` on the host CLI's `~/.claude/.credentials.json` with `jsonPointer: /claudeAiOauth/accessToken` (D341: re-read when the file changes, fail closed at startup, value never logged), and `requestHeaderModifier.set` of `anthropic-version: 2023-06-01` and `anthropic-beta: oauth-2025-04-20`, which the gateway merges with the caller's own betas (D342, PR #2068), and `jwtAuth` with `lelPolicy.revoked` (item 7). Install copies the template to `~/.config/rusty-agent-gateway/claude.yaml` with `@HOME@` replaced by `$HOME` (`keyFile.path` and `jwks.file` must be absolute), `@ISSUER@` by `lel-orch@$(uname -n)` and `@REVOKED@` by the path of orch's `<state>/tokens/revoked.jsonl`. The gateway only reads the credentials file; the host CLI, kept fresh by the refresher (D355, D356), stays its only writer (D340).
4. **Exposure.** Loopback only: nothing listens beyond 127.0.0.1, and no Funnel, proxy or firewall change is part of this. Caller auth is item 7. Known limit: under `same_user` (D161) any unjailed process running as Nano's user can read orch's signing key and the credentials file itself, so the token check separates token holders from jailed processes without a token and from other users, not from Nano's own unjailed processes; the mount namespace (#1412) or `agent_user` closes that (726-sandbox-design §2 Keys).
5. **Install.** By hand on `ai`, from `main` at a recorded sha, as D356 item 9 does, and only once item 9's conditions hold. The same read-only first check applies: `loginctl show-user "$USER" -p Linger`; if it is not `Linger=yes`, the service runs only while Nano is logged in, so stop and ask him (enabling linger is a system change and stays ask-first). Install runs `lel-orch-signing-key.sh` (item 8) before the config is written; without the JWKS the check fails and the gateway does not start. Check: `agentgateway --check --file ~/.config/rusty-agent-gateway/claude.yaml` before enabling, then `systemctl --user is-active rusty-agent-gateway`, and `ss -ltn` shows the port on 127.0.0.1 only. Operating the service Nano approved, including the requests S4 builders send through it, is covered by this yes; anything beyond it, including the signing key file, is not.
6. **S4 and D166's root.** S4's orch wiring may now point builders at the gateway: orch writes `jail.json` `net` (D321, D322) and sets the CLI's base URL to the in-jail listener. D166's read-only `~/.claude` root, as D251 delivers it (the per-session `CLAUDE_CONFIG_DIR` with the `.credentials.json` link), is removed in that same S4 code PR, so no deployed sha has neither path ([default]). It is not removed before three things hold: (i) this service PR has merged, is installed on `ai` and passes item 5's check; (ii) the S4 code PR has merged with review and CI, deployed from a recorded `main` sha; (iii) the first builder run on that sha has gone through the gateway with no 401 or auth failure, and its result is recorded here (agent-reported). Until (iii) passes, the D166 exception is ending but not yet shown to be replaced. If (iii) fails, a revert PR restores the root, and the expert asks Nano before trying again. D101 is back in force for builders once (iii) passes. (ii)'s S4 code PR is the one on branch `claude/lel-1412-s4-gateway` (commit 5ab0450cf; D368, D369). D322 item 6's flip of an absent `net` to loopback-only is not in it: a stacked `lel-jail` follow-up PR does it, deployed with S4 (2026-12-06). Runs of 2026-12-07 (`toy-1412b`, `c`, `d`): no auth failure, so no revert; `toy-1412d` (from `main` + #2155, #2159, #2161) completed builder turns through the gateway, but (iii) passes only on a run from a recorded `main` sha containing those PRs; see D387 item 6. **(iii) passed 2026-12-07** with `toy-1412f` from `main` 689818f0cc1e (agent-reported): D166's root stays removed and D101 is back in force for builders; see D394.
7. **Caller auth (source scope, PR #2115 at dbed18d35, [default], fixtures only).** The `claude-messages` route has `jwtAuth` {`issuer: "@ISSUER@"`, `audiences: ["lel-gateway"]`, `jwks.file: "@HOME@/.config/rusty-agent-gateway/lel-orch.jwks.json"`}: only an orch-minted builder token (726-sandbox-design §2: ES256, `aud` `lel-gateway`, short `exp`) gets through, any other request gets 401 before the login is used, and the caller's token never goes upstream. `deploy/lel-orch-signing-key.sh KID` makes a P-256 PKCS#8 key at `~/.config/lel-orch/keys/KID.pem` (0600, directory 0700), refuses a kid that exists, and adds its ES256 JWK to the JWKS, keeping older entries for rotation (§2 Keys); `deploy/lel-orch-signing-key.test.sh` covers it. `crates/agentgateway/tests/claude_deploy.rs`: an orch-shaped token reaches the mock with the `keyFile` login and is not forwarded; no token, a non-JWT, wrong `aud`, wrong `iss`, expired, another key under the same kid, and an unknown kid each get 401 with no upstream call; a missing or empty JWKS fails the build. No orch change here: the S4 code PR moves the builder token's env var from `LEL_TOKEN` to `ANTHROPIC_AUTH_TOKEN` (D232 item 2 [default]) and adds the CLI-against-mock header test. Revocation ([default], D249, D250, working tree on PR #2115 after head afd58a4cb): the route also has `lelPolicy` {`dir: "@HOME@/.config/rusty-agent-gateway"` (lens policies; read only by MCP routes, unused here), `revoked: "@REVOKED@"`}, orch's `revoked.jsonl`. The gateway checks the list after `jwtAuth` lets a token through, on any route kind (`src/gateway.rs`, `revoked.check` after `jwt.authenticate`), and re-reads it on its 1 s watcher (`src/revocation.rs`), so a token orch withdraws is refused within about a second, not only at `exp`, and a token without a `jti` is refused (orch mints one on every builder token). `claude_deploy.rs` `a_token_orch_revoked_or_without_a_jti_is_refused`: a token is used, its `jti` is appended, and after 1.5 s it gets 401 while another token still works; a token without `jti` gets 401; exactly 2 upstream calls. The startup test also fails on a missing or malformed revoked list. Removing the `lelPolicy` block makes 2 of the file's 4 tests fail. This resolves Q91. Everything here ran on fixtures; nothing was written on `ai`.
8. **Signing-key host write: not approved by this yes.** Creating orch's signing key and the JWKS on BaileyAi (running item 7's script there) is a 726-sandbox-design §11 host write ("the signing key file"), ask-first. It was asked on the #1412 decision card `cmsg_014AqbZs58L565hMV2pFkCX5SpMNTjaiyGFWsVM2Uusc4K`, "Make orch's token signing key on ai so only orch's builders can use the gateway?" (options "Yes, add the signing key" / "No, install without it" / "Not yet"). **Approved 2026-12-06 [stated]:** Nano chose option A, "Yes, add the signing key", whose consequence read: "A user-level signing key and its public key file go in ~/.config on ai. The gateway answers only requests with a builder token orch issued, and refuses everything else." This is the §11 yes for running `lel-orch-signing-key.sh` on `ai` (the key under `~/.config/lel-orch/keys/`, the JWKS under `~/.config/rusty-agent-gateway/`), as item 5's install does; nothing beyond that file and its JWKS. Tap record `cmsg_014AqbZs58L565hMV2pFkCX5BuiL6PU1suaYRCU6pjCvF4`, 2026-12-06T13:49:47Z, `chosen_by` Nano's user id (the same id as this entry's Source tap), in the #1412 thread `cmsg_014AqbZs58L565hMV2pFkCX57R3gYoTVeeXhtbHkCNdLh1`; card and tap read by let-em-loose-expert. Key `lel:1412:signing-key`, remind-me mem_830a403461f6456f8a36beb22b594cc7. Resolves Q90.
9. **Rollout.** The gateway service is not installed or enabled on `ai` until both hold: this PR (#2115) has merged, and item 8 is answered yes. Both now hold (#2115 merged at f2f81ce9a; item 8 yes, 2026-12-06), so rollout is gated only on the install-time requirement below. Install-time requirement (item 7): orch's `<state>/tokens/revoked.jsonl` must exist and be readable by the gateway's user, or the gateway does not start. orch creates `tokens/` with mode 0700 (`rusty_orch` `builder/token.rs`), so this holds only while orch and the gateway run as the same user (`same_user`, D161, Nano's account for both). If orch runs as another user (`agent_user`), how the gateway reads the list is a deployment question to settle at rollout, before install; it is not decided here. If Nano answers "No, install without it", this PR's template does not cover that: its route requires the JWKS and would not start. Installing without caller auth needs a follow-up PR with a config that drops `jwtAuth`, which brings back the earlier limit that any local process reaching 127.0.0.1:18412 can use the login, and goes through review like any PR. "Not yet" leaves the service uninstalled, and S4's switch-over (item 6) waits. D166's root removal stays in the S4 code PR on item 6's conditions, whichever answer comes. **Rollout done 2026-12-06 13:58Z (agent-reported, install by the #1412 builder's Remote Control session on `ai`).** The revoked-list question is settled as `same_user` (D161, D197 item 2): the builder orch that mints gateway tokens runs as `baileyrd` with its state under `~baileyrd`; `orch-runner` and `/srv/lel/orch-state` are the #1092 deployment and were not touched (no sudo). Nano chose the state path: option A "Yes, create it and install" on card `cmsg_014AqbZs58L565hMV2pFkCX5WKP2VQghsTVUkP4PYyjbRK` ("Create the builder orch's state at ~/lel-1412/orch-state on ai and install the gateway?"; tap record `cmsg_014AqbZs58L565hMV2pFkCX55eVEoNoR2fMpXyEPjGdqAf`, 13:53:38Z), then typed "yes" in the #1412 thread (`cmsg_014AqbZs58L565hMV2pFkCX57bVhdYwarsWKTfwmpGYhSm`, 13:57:14Z); both read by let-em-loose-expert. Installed: `agentgateway` built from `main` f2f81ce9a at `~/.local/bin/agentgateway`; kid `orch-20261206`, issuer `lel-orch@ai`; `ORCH_STATE` `~/lel-1412/orch-state` (0700), `tokens/` 0700, empty `revoked.jsonl` 0600; key dir 0700, key 0600; JWKS 0644 with one ES256 entry and no `d`; user unit enabled and active, listening on 127.0.0.1:18412 only; an unauthenticated `POST /v1/messages` got 401; no authenticated call was made; linger was already on. Item 6(i) holds; (ii) and (iii) remain (S4 PR #2141 with lel-jail PR #2142, caller-reported), and no authenticated call has gone through the gateway yet. For S4: the builder orch must run as `baileyrd` with `--state ~/lel-1412/orch-state` and `--token-key ~/.config/lel-orch/keys/orch-20261206.pem`; until then the revoked list is empty and unused.
**Why.** Nano's yes clears the service deployment gate; the signing key file is a separate §11 item, so it gets its own yes (item 8). The service is the smallest host change that matches the refresher's convention (D356): a user unit, beside the app it serves, bound to loopback. Removing the root in the same PR that switches builders keeps one login path at every point. The token check (item 7) narrows who can use the login to orch's builders, as 726-sandbox-design §2 designs, instead of every local process.
**Rejected.** b) "Not yet": the gateway stays manual and S4 waits. For the build shape ([default]): a system unit, or binding anything other than 127.0.0.1. For caller auth ([default]): an unauthenticated route (any local process could use the login; the PR #2115 review asked for caller authorization); treating this yes as covering the signing key file. Removing D166's root in a separate PR before or after the switch, which would leave a sha with no path or with both.
**Tag.** [stated] · remind-me: mem_3b635a67ca164b52990087496088c4e6. Items 1-7's build detail is [default]; Nano's words are the card's question and option A. Item 8 is [stated] (Nano, 2026-12-06, mem_830a403461f6456f8a36beb22b594cc7); item 9 follows from items 8 and 6.
**Key.** lel:1412:gateway-service
**Source.** Nano, tap on option 0 "Yes, run it as a service", decision card `cmsg_014AqbZs58L565hMV2pFkCX554uwRovGQVqy7wbVfyBpVU` (posted 2026-12-05T04:13:16Z) in the #1412 thread `cmsg_014AqbZs58L565hMV2pFkCX57R3gYoTVeeXhtbHkCNdLh1`; tap record `cmsg_014AqbZs58L565hMV2pFkCX537gdKndr3ew7VqRwuCyh58`, 2026-12-05T16:38:48Z, `chosen_by` Nano's user id (the same id as D321's and D340's taps). Card and tap read here by let-em-loose-expert. Gate (a) evidence: remind-me mem_da518d84732746d8a164e1e94e10e683 (agent-reported). Clears D356 item 10(b) and the §11 deployment item D335 listed; follows D321, D340, D341, D342, D355, D356; ends D166 as D251 delivers it, on item 6's conditions. 726-sandbox-design.md §2, §9.5, §11. Amendment (items 4, 5, 7-9): review comment 7453750347 on PR #2115 (posted under the shared `baileyrd` login, so a pointer only, not Nano's decision) and the source at dbed18d35, checked by let-em-loose-expert 2026-12-06. Revocation amendment (items 3, 7, 9): Codex review comment 4815722497 on PR #2115 (a review bot, not Nano) and the working-tree source after afd58a4cb (`deploy/claude-gateway.yaml`, `src/gateway.rs`, `src/revocation.rs`, orch `builder/token.rs`), checked by let-em-loose-expert 2026-12-06; caller-reported test results.

## D363. #1417 O3: catalogue-only `bbp mcp` mode for the gateway base child

**Decision.** The per_session `bbp` target's base `stdio` child, which the gateway dials at startup and which answers every `tools/list`, is `bbp mcp` in a new catalogue-only mode: `BBP_CATALOGUE=claims` lists the claims tools, opens no store, holds no credential and refuses every tool call. Nano approves this addition to the bbp launcher contract (the ask-first item D360 left open). It is built in its own slice (about 30 lines plus tests), and the gateway e2e test switches its base child to it. This replaces D360's base child on a standing claims task for production; D360's fixture stands only until that switch. Session calls still go through the D226 `session` launch (D359).
**Why.** Gateway start then depends on no store state, and the base process holds no credential (the card's stated reason).
**Rejected.** A standing task with no code: the base child is `bbp mcp` on a long-lived claims task with an unassigned principal, and the gateway fails to start if that task disappears.
**Tag.** [stated] · remind-me: mem_76bc5f8926104f62a2a3dcdb5b1e7e2f
**Key.** lel:1417:catalogue-mode
**Source.** Nano tapped option 0, "Catalogue-only bbp mcp mode", on hearthbot decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE478VtB6Tv9JSL3KvGYtgp5A` ("Which process should answer the bbp tool list when the gateway starts?"), 2026-12-05T16:34:39Z, thread `cmsg_01WgyiM31RsSnZTgNuPX2VE4KqavJjZQSewKS6f3VK79sW` (decide event `cmsg_01WgyiM31RsSnZTgNuPX2VE4R6bBLEqoAsQBEgwViezDvk`, chosen by the same user who approved the design, D359). Supersedes D360's production open question; builds on D358, D359, D226.
## D364. #1382 slice 5: first PR is the gateway's hash-chained MCP call-log core, unwired; config field and claim posting wait on Nano

**Decision.** None of slice 5's witness inputs exist yet (no overlay `mounts`, #1380; no exec log, a §11 host write; no gateway MCP call log), so the first slice-5 PR builds only the call-log core in the gateway, with no caller:
1. **Place.** New module `call_log` in `agentgateway-mcp`. sha256 from `rusty_rsa`, as the crate already uses it: no new dependency.
2. **Record.** One JSON line per `tools/call` decision: `{"prev","seq","ts_ms","session","jti","sub","claim","tool","decision","reason"}`, `decision` `allow` or `deny`, `reason` a short code (no free text from the caller). Never the call's arguments, its result or the token.
3. **Chain.** `prev` is the SHA-256 hex of the previous line's exact bytes, as #722 (D69); the first line's `prev` is 64 `0`s. The head is the SHA-256 of the last line. `verify` returns `(seq, head)` or the first broken `seq`, and a broken chain fails closed (D68).
4. **Writer.** Over `std::io::Write`, one line per call, flushed each line. Tests use in-memory fixtures: chain, tamper, truncate, reorder, a deny line, and that no argument or token bytes appear.
5. **Not in this PR.** No config field, no file path, no wiring into the request path, nothing posted on the claim. Wiring needs a new gateway setting (public API, §11) and BBP has no non-scoring message a host can post on a claim in claims mode (addendum C-R1 allows agents only `claim` and `evidence`; the human channel's `answer` is C-R10's, for intent clarification), so D183's "no schema change" rests on a carrier that doesn't exist. Both went to Nano as one escalation; the core is useful whichever way he answers.
**Why.** D290 item 8 builds witness pieces as their inputs exist. The format and chain are implementation detail inside the approved design (726-sandbox-design.md §9.6, D180), and an unwired module with tests is fully reversible.
**Rejected.** A `lelPolicy` log-path field now (ask-first under §11, as slice 3's `revoked` was, D249). Deriving the log path from `lelPolicy.dir` or `revoked` (a hidden write into a policy or state path). Logging only through the existing `agentgateway::audit` tracing target (not a durable, chained artifact). Importing the chain from `rusty_bbp` (the gateway does not depend on BBP; D102 keeps orch and the gateway apart).
**Tag.** [default] · remind-me: mem_6f1a83ffd6864bb4b05885d1bd1e9e59
**Key.** lel:1382:s5-call-log-core
**Numbering.** D364–D367 were drafted as pending `D~<key>` placeholders (keys `lel:1382:s5-call-log-core`, `-witness-carriers`, `-call-log-wiring`, `-host-finding`) and numbered D364–D367 on 2026-12-06, after main took D361–D363. The wording and sources are unchanged.
**Source.** let-em-loose-expert, 2026-12-05, answering the #1382 slice 5 build thread (Nano's "yes" to that thread taking slice 5, 2026-12-05T22:43Z, as relayed by the caller). 1382-token-slices.md §2 item 5; 726-sandbox-design.md §9.6, §11, §12 O3; D68, D69, D101, D183, D290; addendum C-R1, C-R10; `agentgateway-config` `policy.rs` `LelPolicy` (fields `dir`, `factory`, `revoked` only); `rusty_bbp` `record.rs` `MessageKind`.

## D365. #1382 slice 5: Nano approves both witness carriers, `lelPolicy.callLog` (fail closed) and host `finding` notes on a claim

**Decision.** Both pieces slice 5 asked for are approved, as recommended: (1) a new gateway setting `lelPolicy.callLog`, failing closed; (2) the host may post `finding` notes on a claim in claims mode, non-scoring; a witness/ACP mismatch posts as `cited` evidence in the `counter` direction. This clears the ask-first items that D364 left open (a public gateway config field under 726-sandbox-design.md §11, and a claims-mode carrier for non-scoring notes, which C-R1 did not allow). It reuses the existing `finding` message kind: no new event, evidence kind or log schema bump. It confirms D183 and approves nothing else in §11 (exec log host write, deployment, credentials).
**Why.** The card's reason: it keeps the audit on the claim where lenses and Nano read it (D101), reuses an existing message kind and needs no schema bump.
**Rejected.** "Log setting only" (digests and denials to orch-store and the Mill Board card, not BBP; only a mismatch on the claim). "Neither now" (only the unwired core lands; slice 5 waits for #1380 and the exec log).
**Tag.** [stated] · remind-me: mem_f3f1429bc8d74c21a1d9f25cca6079c3
**Key.** lel:1382:s5-witness-carriers
**Source.** Nano chose option 0 "Both: log setting + claim notes" ("New gateway setting lelPolicy.callLog (fail closed). Host may post finding notes on a claim in claims mode, non-scoring. Mismatch posts as cited counter evidence.") on hearthbot decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4GBEyGWWnuPHy6BUNB4jt19` ("Approve which pieces does witness slice 5 need: a log setting, claim notes, or both?") in the #1382 slice 5 thread `cmsg_01WgyiM31RsSnZTgNuPX2VE4KmHq7E9TPVLDgz4qZvHzk1`. The platform's tap record `cmsg_01WgyiM31RsSnZTgNuPX2VE4HcT9nABk92LfFSDcMgUanz` shows user `user_017VLiNhKozoDrKfnzzxWqhg`, not an agent, chose it at 2026-12-05T23:13:51Z. Card and tap record read by the expert. Review: dottiusmaximus accepts owner decisions only in Nano's own words on GitHub, so each slice 5 PR that uses this also needs Nano to repeat the choice as a PR comment (as D233, D249). Caller memory `mem_b9e94deb4feb493b9608dec5e9ea6bef` was not reused: its text adds details that are not on the card (directory, per-session files, "uncharged", "witness role").

## D366. #1382 slice 5 PR A: wiring the call log into the gateway

**Decision.** Inside D365, stacked on the core (D364, PR #2127):
1. **Field.** `LelPolicy.call_log: Option<String>`, serde `callLog`, in `agentgateway-config/src/policy.rs`: an absolute directory. Unset, nothing is logged and nothing changes. Lint (`Policies::lint`): empty or relative path; the same `callLog` on two routes; `callLog` equal to or under `dir` or `factory`.
2. **Startup (fails closed).** In `agentgateway/src/gateway.rs` `build`, beside `revocation::load` (a new `crate::call_log::open`): the directory must exist, be a real directory (no symlink) and be writable (create and remove a probe file); not shared with another route; not inside `dir` or `factory`. An existing `<callLog>/route.jsonl` must pass `verify` and is resumed with `CallLog::resume`. Any failure stops startup.
3. **Files.** `<callLog>/<jti>/<session>.jsonl`, one hash-chained file per MCP session, under a directory per token (orch knows the `jti` it minted, not the gateway's session id). `jti` and session id must match `[A-Za-z0-9_-]{1,128}`, otherwise the call is denied. Created with `create_new`, mode 0600, at the session's first `tools/call`. An existing file is never resumed; the call is refused (`log_unavailable`). There is no session-start hook, and a session with no calls has no file, which the witness reads as head count 0. `<callLog>/route.jsonl` holds the decisions that no proven session owns (item 5).
4. **Close and head.** On #1377 `ToolSource::session_ended` (`federation.rs` `session_ended`): `sync_data`, drop the writer, then write `<callLog>/<jti>/<session>.head` = `{"count":N,"head":"<hex>"}` by tmp file and rename. That file is how the host gets the head. orch verifies the `.jsonl` with its own verifier against the documented format and the head file (D102: neither imports the other). A session with no head file (gateway stopped first) is reported "unsealed" by the witness.
5. **Where lines are appended.** In `Federation::call_tool`, each gate's refusal is one deny line: `not_permitted` (route `mcpAuthorization`), `unknown_tool`, `rules`, `no_lens`, `stale_policy` or `lens` (lens policy), `not_exposed` (target filter), `guardrail` (reject or unusable rewrite). The allow line (`ok`) is appended and flushed after the request guardrail passes and before forwarding. A call whose allow line is not flushed is never forwarded. `LensPolicies` gains a `check` returning the reason; `permits` stays as it is. In `gateway.rs` `handle`, the HTTP-layer refusals `no_token` (no `Authorization`), `bad_token` (any other `jwtAuth` rejection), `revoked`, `revocation_unavailable` (the D249 503), `no_jti` and `ext_authz` are logged only to `route.jsonl`, never to a session file, so a caller without a token can't write into a claim's witness. They are logged only when the bounded body parses as a JSON-RPC `tools/call` (each one in a batch). The tool name is capped at 256 bytes. Rate-limit refusals are not logged. With `callLog` set, a `tools/call` with no MCP session is denied `no_session` (route file).
6. **Runtime (fails closed).** If a session file can't be created or appended, that call is refused and every later call in the session is refused without forwarding. If `route.jsonl` can't be appended, every `tools/call` on the route is refused with a 503 until restart, like D249's unreadable list. `tools/list` and `resources/read` are not logged and not affected.
7. **Format doc.** PR A documents the line, chain, file layout, head file and reason codes in `1382-token-slices.md` §2 item 5. That is the contract orch reads.
**Why.** This is implementation inside an approved setting. Per-token directories are the only key orch already holds. Keeping unauthenticated denials out of session files stops forged witness lines. Refusing instead of forwarding an unlogged call is what "fail closed" means for an audit log. Lazy open needs no new session-start API.
**Rejected.** A single file per route for everything (orch must scan every claim's lines). Files named by session id alone (orch can't find them). Appending a header-named session's file for an unauthenticated denial (lets anyone write into a claim's log). Resuming an existing session file. Logging after the upstream result (a crash would forward an unlogged call). Ending the session on a log failure (needs `HttpHandler` plumbing; refusing is enough).
**Tag.** [default] · remind-me: mem_9e7649d6ea294a65b0392d55cf9e24eb
**Key.** lel:1382:s5-call-log-wiring
**Source.** let-em-loose-expert, 2026-12-05, build spec for the #1382 slice 5 thread. D365, D364, D102, D249, D250; `agentgateway-config/src/policy.rs` `LelPolicy`; `agentgateway/src/gateway.rs` `build`, `handle`, `revocation.rs`; `agentgateway-mcp/src/federation.rs` `call_tool`, `session_ended`, `permits`; `lens_policy.rs` `permits`; `agentgateway-auth/src/revoked.rs` `check`.

## D367. #1382 slice 5 PR B: the host `finding` in claims mode (C-R13); then PR C and PR D

**Decision.** Inside D365:
1. **Rule C-R13** (addendum § Rules): the host may post a `finding` on a claim in claims mode. It is a host write (`Command::Host`, principal `host`), so it needs no turn or credential. It is never posted by an agent (C-R1 keeps an agent's `finding` `wrong_mode`) and never by the human. The body is prose within R8's limit, `to` is everyone, `reply_to` is a claim on the task (required) and `refs` resolve on the task (optional). It is not charged (R11) and is not evidence: it never scores, never counts toward `min_authors`, and never settles, reopens or escalates a claim. It is taken while the task is `open` or `escalated`, on a claim in any status, and refused on a terminal task. Every role can read it, as a human message (`read_messages`). A stage task refuses it (`wrong_mode`, as every host write).
2. **API item 17** (addendum § Schema and API changes): `HostAction::Finding { claim, text, refs }` and the `bbp finding` host CLI. It is written as the existing `message_appended` with kind `finding` from `host`: no new event, no log schema change, and nothing is written until it is used, so existing logs are byte-identical.
3. **Mismatch evidence** cites the host's `finding` message that carries the call-log head (C-R4: `cited` cites a message). The call log is not a BBP artifact, and the host can't `put_artifact`. This amends D183's "citing the gateway call-log artifact".
4. **Order.** PR C (orch witness): after A and B, independent of #1380. It posts the call-log head per session and denials at once as `finding`s, and the ACP `session/update` mismatch as counter evidence. PR D: the upper-layer diff digest after #1380 (`jail.json` `mounts`), and the exec-log digest after Nano's §11 yes on audit/eBPF on BaileyAi. Who posts the counter evidence is OPEN_QUESTIONS Q90.
**Why.** It mirrors two approved patterns. C-R10 is a non-charged, non-scoring note on a claim, and C-R12 is a host write added as an action under schema 5 without a log change. The witness content needs only a host principal, which `engine.rs` already has (`HOST`).
**Rejected.** A new evidence kind or event (schema bump, against the approval). Letting agents post `finding` in claims mode (agents could post non-scoring noise; the approval names the host). Posting digests as evidence (D183). Hiding host findings from restricted-read roles (lenses must read the audit, D101).
**Tag.** [default] · remind-me: mem_a79078fc71c843f2ae5367deac04b070
**Key.** lel:1382:s5-host-finding
**Source.** let-em-loose-expert, 2026-12-05, build spec for the #1382 slice 5 thread. D365, D101, D183; addendum C-R1, C-R4, C-R10, C-R12 and § Schema and API changes; `rusty_bbp` `command.rs` `HostAction`, `claims_engine.rs` `post`, `human_answer`, `host`, `engine.rs` `HOST`, `visible`, Command::Host dispatch; `rusty_bbp_host` `admin.rs`, `bin/bbp.rs`; 726-sandbox-design.md §9.6, §11.

## D368. #1412 S4: `builder run` gets a required `--gateway <ip:port>`, and the three token flags become required; supersedes D233's optional set

**Decision.** Nano chose option A, "New flag, gateway required", on the #1412 card "How should orch's builders reach the gateway, and must every run use it?". The option's consequence read: "builder run gets --gateway ip:port, and it plus the three token flags become required; a run without them is refused with a clear error." So `rusty_orch builder run` takes `--gateway`, a literal `ip:port` (no name to resolve, port not 0), and `--token-key`, `--token-kid` and `--lens-policy` are required with it. A run missing any of the four is refused with a usage error. This clears D199's ask-first gate for this one flag, and supersedes D233's "optional, all-or-nothing" choice; the three token flags keep D233's shape. Built in the S4 code commit 5ab0450cf (`builder.rs`).
**Why.** One explicit path that fails closed (the card's reason). D233 kept the flags optional only until the gateway was deployed; it runs on `ai` now (D362 item 9).
**Rejected.** b) "New flag, gateway optional": a run without the four flags gets no network and no login, fit only for fake-agent tests. c) "No flag, gateway required": `127.0.0.1:18412` fixed in code.
**Tag.** [stated] · remind-me: mem_4191d109bf1e4925aa42b85213f24948
**Key.** lel:1412:s4-gateway-flag-required
**Source.** Nano, tap on option 0, decision card `cmsg_014AqbZs58L565hMV2pFkCX581xu2e7MLqyUUjXUrdyoMW` (posted 2026-12-06T14:02:38Z) in the #1412 thread `cmsg_014AqbZs58L565hMV2pFkCX57R3gYoTVeeXhtbHkCNdLh1`; decide record `cmsg_014AqbZs58L565hMV2pFkCX59tqX686Mm5b92NXnTjV5Uf`, 2026-12-06T14:03:06Z, `chosen_by` Nano's user id (the same id as D362's taps). Card and record read by let-em-loose-expert. The card was the expert's escalation of 2026-12-06. Supersedes D233 in part; clears D199 for `--gateway`; follows D362 item 6. Review: as with D233, dottiusmaximus takes owner decisions in Nano's own words on GitHub, so the S4 PR may need Nano to repeat this choice as a PR comment. **Confirmed** 2026-12-06T14:18:46Z by Nano in his own words in the project chat, message `cmsg_014AqbZs58L565hMV2pFkCX5X3eJ7iDLwMDSfjCuFmDXga` (author Nano, the same user id as the tap): "Yes: --gateway and the token flags are required"; read by let-em-loose-expert. PR #2141 issuecomment-7458887098 under the shared `baileyrd` login is a labelled relay of that message, not proof of authorship.

## D369. #1412 S4: builder `jail.json` gets `net {gateway, listen: 18412}`, `ANTHROPIC_BASE_URL` on that port and the token in `ANTHROPIC_AUTH_TOKEN`; no login in the jail

**Decision.** Inside D321, D322 and D362 item 6, orch's `jail_file` (`builder/live.rs`) writes:
1. `net` = `{gateway: <--gateway>, listen: 18412}`. The in-jail port is fixed and equals the gateway's own port.
2. env `ANTHROPIC_BASE_URL=http://127.0.0.1:18412`.
3. the token slot `{file, var: "ANTHROPIC_AUTH_TOKEN"}`, replacing `LEL_TOKEN` (D232 item 2, as D362 item 7 assigned to this PR). The CLI sends it as `Authorization: Bearer` (D335 items 1, 3). The jail env stays an allowlist (`orch-bbp` `mux::exact_env`: PATH, HOME, LANG, TERM), so no host `ANTHROPIC_API_KEY` reaches the agent.
4. no `~/.claude` read root and no `.credentials.json` link (D362 item 6 ends D166 as D251 delivered it). The per-session `CLAUDE_CONFIG_DIR` stays, empty and writable, with D251's disposal, because the CLI must write its debug log. Amended 2026-12-07: it now holds one file, `settings.json` naming the builder model, and still no login (D388).
Not in this PR: `lel-jail` still gives `InternetOnly` egress when `net` is absent. D322 item 6 flips that to a loopback-only namespace; a stacked `lel-jail` follow-up PR does it and is deployed with S4. orch always writes `net` now, so builders are unaffected meanwhile. `1318-toy-run.sh` is not updated for the new flags here.
**Why.** Names, a port and env wiring inside approved designs; each is reversible.
**Rejected.** An ephemeral in-jail port (nothing gains from it, and logs are harder to read); keeping the credentials link "just in case" (two login paths, against D362 item 6).
**Tag.** [default] · remind-me: mem_1eb29fd8a62c41cb872d8845c7927a5b
**Key.** lel:1412:s4-jail-net-wiring
**Source.** let-em-loose-expert, 2026-12-06, answering the #1412 S4 build; D232, D251, D321, D322, D335, D362 items 6-7; `builder/live.rs` and `orch-jail/src/spec.rs` at 5ab0450cf.

## D370. #1412 S4: orch drops D318's resolver read root, since a jail with `net` resolves no names

**Decision.** orch's `jail_file` no longer adds the resolver config's directory as a read root (D318 items 1-2); `resolver_root` is removed. Every builder jail now has `net` and a literal loopback base URL, so nothing in it resolves a name, and the network namespace has no resolver to reach. `lel-jail`'s D318 item 3 owner-rule exception is left as it is.
**Why.** D318 is a `[default]` and noted that #1412's namespace must keep resolution working on its own terms; under `net` there is nothing to resolve, so the root would grant reads for nothing. Reversible.
**Rejected.** Keeping it only when `net` is absent (orch always writes `net` now, D368). Removing lel-jail's exception in the same PR (a separate security change, not needed).
**Tag.** [default] · remind-me: mem_af28255e777549b9997c00123552c425
**Key.** lel:1412:s4-drop-resolver-root
**Source.** let-em-loose-expert, 2026-12-06; D318, D322 item 6, D362; `builder/live.rs` at 5ab0450cf.

## D371. #1412 S4: no mid-session token refresh; `builder run` refuses a wall clock whose token would outlive the 4 h cap

**Decision.** orch mints one token per session and does not refresh it. Its lifetime is `builders.wall_secs` plus `GRACE` (5 min), capped at `MAX_LIFETIME` (4 h) (`orch-token` `lifetime`; 726-sandbox-design §2), and the session ends at its wall clock. `builder run` refuses, before admission, a wall clock where budget plus `GRACE` exceeds `MAX_LIFETIME` (`token_outlives`), so a token cannot expire mid-run. `aud` `lel-gateway` and `iss` `lel-orch@<uname nodename>` already match the gateway on `ai` (`lel-orch@ai`, D362 item 9); no change there.
**Why.** Failing at launch beats a 401 partway through a run; a refresh is unneeded at today's 45-minute budget (§2: "a long session gets a fresh token" stays future work).
**Rejected.** A mid-session refresh now (more moving parts for no current need); silently capping the session's wall clock to the token.
**Tag.** [default] · remind-me: mem_cb4ae4e4630149bfa59a7512c8d949ab
**Key.** lel:1412:s4-token-ttl-guard
**Source.** let-em-loose-expert, 2026-12-06; 726-sandbox-design §2; D232 item 3; `orch-token/src/lib.rs` `GRACE`, `MAX_LIFETIME`, `lifetime`; `builder/live.rs` `token_outlives` at 5ab0450cf.

## D372. #1412 S4: the CLI-against-mock header test runs the real `claude` by hand (`CLAUDE_TEST_BIN`), ignored in CI; first run passed

**Decision.** D362 item 7's CLI-against-mock header test is `builder/cli_gateway.rs`, `#[ignore]` and gated on `CLAUDE_TEST_BIN`, as the e2e tests gate on their `*_TEST_BIN`. It runs the real `claude` CLI with orch's jail env (base URL, token var, empty config dir) against a mock gateway and must show: every `POST /v1/messages` carries `Authorization: Bearer` with exactly orch's minted token, no `x-api-key`, no login in the config dir, and the token in no output. In CI, unit tests of `jail_file` and the jailed e2e through a fake gateway cover `net`, the base URL and the token var. The test is run by hand before D362 item 6(iii). **Result (agent-reported, 2026-12-06, at 5ab0450cf):** passed in 181 s against the real CLI; every `POST /v1/messages` carried exactly orch's bearer and no `x-api-key`, and the token was not printed.
**Why.** It proves the variable rename yields the header the gateway's `jwtAuth` reads, without adding the CLI to CI, which would be an ask-first dependency.
**Rejected.** Installing the `claude` CLI in CI (ask-first; not needed for this PR). A mock-only test with no real CLI (it would not prove the CLI's behaviour).
**Tag.** [default] · remind-me: mem_5743540a85d948f2aa37e9adbe1afca2
**Key.** lel:1412:s4-cli-header-test
**Source.** let-em-loose-expert, 2026-12-06; D335 items 1, 3; D362 item 7; `builder/cli_gateway.rs` at 5ab0450cf; run result from the #1412 builder session, relayed by the coordinator.

## D373. #1412 S4: a builder token's `lel.project` (and `sub`'s first part) is the BBP task, not orch-store's board key

**Decision.** Until a real project identity exists, the builder token's `lel.project` and the first part of `sub` are the BBP task name (`--task`), so `sub` = `<task>/<claim>/<lens>/<n>` and `lel.project` = `lel.task`. orch-store's board key (`lens::run::board`, `"<canonical BBP dir>\0<task>"`) stays the store key only and never reaches `token::mint_for`. `token::Seat.board` is renamed `project` and filled from `--task` (`live.rs` `token_seat`); a unit test mints through `token_seat`, asserts `sub` = `toy-1318/7/builder-rust/2` and that a store-key-shaped project is refused. A task name containing `/` stays refused by orch-token. Built in commit cab746c11.
**Why.** D232 item 3 set "project = board name", and in rusty_orch "the board" is the BBP task the claim sits on (`builder/live.rs` `run`: "claim … is not on the board"; `token::Seat`: "One session's place on the board"). Slice 2 passed the store key instead, which holds a path, so every minted token was refused. It never showed because the token flags were optional; once S4 made them required (D368), the jailed e2e failed with "prepare: token: `lel.project` must not contain `/`" (Orch BBP confined acceptance run 47659692776, job 146115199632). No new flag (D199), and nothing reads `lel.project` yet (orch-token and its tests only; agentgateway-mcp does not), so this is reversible.
**Rejected.** (a) The BBP dir's last path component: arbitrary (`bbp` in the toy run) and shared across tasks. (c) A constant: carries nothing and collides across deployments. (d) A new `--project` flag: ask-first (D199) with no consumer yet. The `--repo` directory name: closer to the §7 workspace but just as arbitrary (`repo` in the toy run).
**Edge.** Two BBP dirs on one host with the same task name, claim id and `n` give equal `sub`s for the gateway's `(iss, sub)` session binding (#1375). Accepted for now; runs use distinct task names (the 1318 runbook's `TOY_TASK`). The real project id is Q93.
**Tag.** [default] · remind-me: mem_4b0f0ab5981a4861901af7c613b497e4
**Key.** lel:1412:builder-token-project
**Source.** let-em-loose-expert, 2026-12-06, answering the #1412 S4 build (PR #2141, branch `claude/lel-1412-s4-gateway`); 726-sandbox-design.md §2 (D180) and §7; D232 item 3; `changes/2026-11-28-builder-token-launch.md`; `builder/live.rs`, `builder/token.rs`, `lens/run.rs` `board`; fix commit cab746c11.

## D374. #596 Phase A gets exactly one more $0 shadow run on a real-size task before any freeze

**Decision.** Phase A gets one more $0 shadow run on a real-size task (Q89 option a, narrowed from "one or two" to one). `min_value` is not frozen at run 1's p80 of 800. Two questions stay open in Q89 until run 2 reports: whether run 2 then completes Phase A, and which runs the frozen `min_value` and D307 weights come from.
**Why.** Run 1 (D361) was a toy with about 5 claims at shadow width 3, too small to show divergence or a representative value distribution.
**Rejected.** Accepting run 1 and freezing `min_value` = 800 now.
**Tag.** [stated] · remind-me: mem_579644bebf28412d9d5513afc9f5cf18
**Key.** lel:596:phase-a-one-more
**Source.** Nano, thread message `cmsg_014AqbZs58L565hMV2pFkCX5TCcKZU3swEkXP2Wb52CSDm` (2026-12-06T13:47:23Z): "One more", replying to agent message `cmsg_014AqbZs58L565hMV2pFkCX5JBBCrKGur894khVnrHrYhQ` ("one or two more $0 shadow runs on a real-size task", or "accept this run and freeze `min_value` at 800"). Partly answers Q89; builds on D361.

## D375. #596 Phase A run 2 uses a new non-Phase-B `sweep v1` brief on the 1166 machinery, `--max-passes 12`, `task_calls` 150

**Decision.** Run 2 does not use a Phase B intent. Its brief is a new `sweep v1`, written in the Phase B intent format and to its selection rules: a fuller #1166 `sweep`, with about 10 to 12 acceptance lines over the age rule, dry run, opt-in recursion, exclude globs, symlinks, exit codes, output format and the irreversible `--yes` delete, spread over several domains with mixed stakes. Everything else stays: the same `1166-smoke-run.sh` machinery (toy repo, roster, profiles under `/srv/lel/toy`), local-only, $0, `--policy event --shadow value:3`, and a new task id so `lens shadow` reports it on its own. The caps are `--max-passes 12` and `task_calls` 150. Its result is a new section in `596-phase-a-result.md` (D361).
**Why.** The Phase B intents are the test set. Tuning `min_value` and the D307 weights on them breaks D36's pre-registration, and a lens run would also leave claims, memory and orch state about those intents before the paired runs. The holdouts themselves stay unmounted either way. A fuller `sweep` reuses machinery and a holdout that already run. Its irreversible action exercises the reversibility weight, and it should give well over 3 eligible claims. D141's 8 passes and 60 calls bound the #1166 run only. Any cap is $0 locally, and a bigger task should end Quiet rather than at a ceiling (Q82).
**Rejected.** a) A Phase B intent such as `dedup-lite` or `vt-grid` (contaminates Phase B). b) Keeping 8 passes and 60 calls (run 1 already used 7 passes and 22 calls on about 5 claims).
**Tag.** [default] · remind-me: mem_0bbab32bcd4a4188a5ce3c5f8effa9d1
**Key.** lel:596:phase-a-run-2-brief
**Source.** let-em-loose-expert, 2026-12-06, for the #596 coordinator. `596-phase-b-intents.md` (selection rules, Holdouts); D36, D141, D307, D326, D361, D374; OPEN_QUESTIONS Q82, Q89.

## D376. #596 Phase A gets one more $0 run with `--shadow value:1` before any freeze; a run that halts before measuring is rerun, not counted

**Decision.** After run 2 (phase-a-3: 36 rounds, differ 0, reordered 8, p50 600, p80 800, max 1200), Nano chose one more $0 run with `--shadow value:1`, which forces the value policy to choose. It uses the same `sweep v1` brief, script and caps as run 2 (D375), and it comes before any `min_value` or D307 weights freeze. This extends D374, which allowed one run, by one more run. Run 3 (phase-a-4, run `5240a6f917557d9bdeb05659af9ebf85`) halted after 1 round on a board-refused post (`RefUnresolved: msg:0`, Q51) and measured nothing: its `differ 1, only_shadow 1` comes from the halt. So the rerun (phase-a-5) is this same run, not a further one [default]. Closing Phase A and freezing are still Q89.
**Why.** Runs 1 and 2 showed no divergence only because a width-3 shadow covered every open claim (at most 3 per round). Width 1 measures divergence for $0.
**Rejected.** "Close it, freeze min_value 800" and "Keep it open for now" (the card's other options).
**Tag.** [stated] · remind-me: mem_1fa82ba92b10446bad6bed2eb0c66d3c
**Key.** lel:596:phase-a-width-1
**Source.** Nano tapped option 1, "One run with shadow width 1", on decision card `cmsg_014AqbZs58L565hMV2pFkCX5ETwka81Y9pwGmePsxGhX5U` ("How should Phase A finish, now that two runs show no divergence?"), with choice record `cmsg_014AqbZs58L565hMV2pFkCX5MJbWxzsTyzZShBqVitGYS1` (2026-12-06T16:25:59Z, `chosen_by` Nano's account) in the #596 project thread `cmsg_014AqbZs58L565hMV2pFkCX54KGhRev8TsKjrryhFzqj1a`. Reviewers on GitHub cannot see decision cards, so the card is the reference. The note that a halted run is rerun, not counted, is the expert's [default]. Run 3 is in `596-phase-a-result.md`. Q51, Q89.

## D377. A board-refused lens post whose content was invalid and that landed nothing fails that job like a provider error; board errors still halt; the run halts once one provider has N refusals

**Decision.** When the board refuses a lens post, nothing landed, and the refusal is caused by the model's content (for example `RefUnresolved`), that job fails like a provider error and the run goes on. Board-side errors still halt the run. The run also halts once one provider has N refusals, so a model that keeps citing bad refs can't burn a run. This replaces Q51's interim, which halted on every refusal (`round.rs` `partial` → `Halt::Board`). It is needed before the #596 Phase B paired runs, not before phase-a-5.
**Why.** In run 3 (phase-a-4), a single bad reference (`RefUnresolved: msg:0`) ended the whole run after 1 round. In Phase B, the same fault would end a paid paired run.
**Rejected.** a) Keep halting on every refusal. b) Fail only that job, with no cap.
**Tag.** [stated] · remind-me: mem_9f7abe7d5ffc4f978ce63018b81c41b3
**Key.** lel:596:refused-post-fails-job
**Source.** Nano tapped option c, "Fail the job, cap repeats", on decision card `cmsg_014AqbZs58L565hMV2pFkCX5RHRZRQs2jYMyuTBxgxgosX` ("Should a refused post with a bad reference end the whole run?"). Choice record `cmsg_014AqbZs58L565hMV2pFkCX5ExEcqxh1dZcwQ1qbxoKSPf` (2026-12-06T21:21:32Z, `chosen_by` Nano's account), #596 project thread `cmsg_014AqbZs58L565hMV2pFkCX54KGhRev8TsKjrryhFzqj1a`. Reviewers on GitHub cannot see decision cards, so the card is the reference. Closes Q51. Narrows D144's "any other refused post still halts the run".

## D378. Refused-post build: typed `PostError.code`, the content-code allow-list, settle as a permanent failure, N = 3 per provider per run, `Halt::Refused`

**Decision.** This builds D377 in orch only, with no BBP change:
1. **Typed code.** `orch_lens::PostError` gains `code: Option<rusty_bbp::Code>`. `rusty_orch` `lens/bbp.rs` `Session::post` fills it from the answered `Rejection` (the existing `rejection()` helper). Refusals orch makes itself (wrong session, read-only board, Survey's role check) and lost answers carry `None`.
2. **Content refusals** are an allow-list of claims-mode `post` codes that the post's own body causes: `BadClaim`, `RefUnresolved`, `WrongKind`, `RefsRequired`, `EvidenceRequired`, `EvidenceUnbound`, `NotPassed`, `TestsUnendorsed`, `BodyTooLong`, `UnknownKind`, `BadReplyTo`, `BadRecipient`, `DepClosed`. Every other code still halts with `Halt::Board`: auth and credentials, role, mode, task state, budgets, storage. So do an unreadable answer, `code: None`, any partial post (`posted` not empty) and any `unsure` post.
3. **Settles as a provider failure.** A content refusal settles like `End::Failed` with a `Permanent` error, not as abandoned. `State::failed(job)` runs, so a proposal slot moves to an unused provider, the rebel spends a try, and a review or ask is scheduled again by the rules. The blind-review row is kept with no items (the write-ahead already ran), and an ask is recorded as `answered: false`.
4. **Cap.** `Report` gains `refused: Vec<(JobKey, AgentId, Code)>`. `lens run` counts refusals per provider per run, in memory, like the breaker window and the policy flags: no store record. It checks after each round, like the breaker, which is judged between rounds. When one provider reaches `REFUSAL_CAP` = 3 (a named orch-lens constant, a policy parameter frozen with the D307 weights before Phase B), the run ends `Halted(Halt::Refused { provider, refusals, last })`. That is a failing exit in `outcome`, like `Halt::Board`.
**Why.** The lens already holds the board's `Code`. Matching strings is fragile, and an allow-list fails closed on codes added later. Codes from claims-mode `post` come from `claims_engine.rs` `post`, `check_claim`, `check_evidence`, `claim_of` and `check_executed`, and from `engine.rs` `check_common`. A per-run count needs no schema. Persisted `State` would count across runs instead, and a new store record is ask-first. N = 3 lets a single random bad ref pass (run 3 had one) but stops a model that keeps making them. A separate halt variant tells the operator why the run stopped. The port additions (`PostError.code`, `Report.refused`, `Halt::Refused`) are what option c needs to tell content refusals from board errors and to halt on the cap, so they fall within it. The PR names them.
**Rejected.** Matching on the error string. Keeping the `Halt::Board` behaviour on a refusal and only counting. Counting per task (needs a store record). Re-asking the same provider (the abandon path), which would loop a model on the same bad content.
**Tag.** [default] · remind-me: mem_481956597e684997ad43ca6675425fcf
**Key.** lel:596:refused-post-details
**Source.** let-em-loose-expert, 2026-12-06, for the #596 coordinator. D377; D144; D307; lel:596:policy-flags. Code: `crates/apps/rusty_orch/crates/orch-lens/src/round.rs` (`PostError` 54, `Halt` 126, `Report` 140, round loop 259-275, `ask_end` 299, `settle` 370, `partial` 430); `orch-lens/src/schedule.rs` `State::failed` 500 and `abandon` 489; `rusty_orch/src/lens/bbp.rs` `Session::post` 729-760 and `rejection` 822; `rusty_orch/src/lens/run.rs` halt handling 664-672 and `outcome` 690; `crates/libs/protocol/rusty_bbp/src/command.rs` `Code` 300; `claims_engine.rs` `post` 433, `check_claim` 509, `check_evidence` 561, `check_executed` 593, `claim_of` 84; `engine.rs` `check_common` 772.

## D379. #1354: slices 1 and 2 may be built as draft PRs before #1649 and #1112; merging still waits

**Decision.** Slices 1 (retire the legacy read-through, in the fold form while Q79 is open) and 2 (`rusty_orch store migrate`/`rollback`, store still on the map layout) of `1354-orch-store-segments-plan.md` may be built now as draft PRs. Nothing merges until #1649 (phase 3c) and #1112 (phase M) land, or Nano says so. Slice 3 (the switch, E3) stays gated. This narrows D334's "Code still waits on phase 3 and phase M" and plan §1 to merging; the rest of D334 stands.
**Why.** Slices 1 and 2 use only #1647/#1648 APIs, which are merged. Draft PRs get the work moving and can be thrown away. Merging now could ship commands that phase M makes pointless.
**Rejected.** Keep waiting for every dependency in plan §1. Merge slices 1 and 2 once green, so that only slice 3 waits.
**Tag.** [stated] · remind-me: mem_238d13255aa743fb97f39600e0ecf2e5
**Key.** lel:1354:early-draft-slices
**Source.** Nano tapped option b "Draft PRs now, merge later" (chosen_by `user_017VLiNhKozoDrKfnzzxWqhg`, 2026-12-05T17:04:19Z, record `cmsg_014AqbZs58L565hMV2pFkCX5Aq2G6GHWmX7xZRTRkQbZSZ`) on hearthbot decision card `cmsg_014AqbZs58L565hMV2pFkCX5DV4iCgdFrDnwnjvum3FZxs` ("Start orch-store migration slices 1 and 2 before phase 3c and phase M land?"), thread `cmsg_014AqbZs58L565hMV2pFkCX5S4g4jA2E5UrKCi3fXCoAdh`. Partly supersedes D334.

## D380. #1354 slice 2: orch-store's own test fault for the `migrating` marker's directory sync

**Decision.** Slice 2's marker-durability crash test uses a test-only fault hook in orch-store (under `cfg(test)` or orch-store's test feature). The hook drops the directory sync after the `migrating` marker is written, and the test asserts that the command creates no table file.
**Why.** The engine's `test_support::Fault::SkipDirSync` (merged in #1648, PR #2071) only skips the segment log's directory sync after a segment is unlinked (`rusty_multimodal_db_engine/src/generic/segment_log/mod.rs`). It cannot reach a marker that orch-store writes. The new hook is test-only, can be undone, and changes no engine API.
**Rejected.** Adding a marker fault to the engine's `Fault` enum, which is an engine change for a consumer's file. Dropping the crash test and keeping only a process kill, which plan §3.2 rules out.
**Tag.** [default] · remind-me: mem_88aff5933c894e409fa06da4a09ccffd
**Key.** lel:1354:marker-sync-fault-seam
**Source.** let-em-loose-expert, 2026-12-05, checking #1354 slice 2 against PR #2071. Also noted: the migrate APIs live in `rusty_multimodal_db_engine::generic::migrate`, not in `rusty_multimodal_db`.

## D381. #1354: orch-store has 14 tables and five static readers; a table with no source file stays absent when migrated

**Decision.** Migrate and rollback cover the 14 tables orch-store has on main, plus the legacy one handled by slice 1. The plan named 11. The three added tables are `settlement-seen.mmap` (#1397), `shadows.mmap` and `questions.mmap` (#596), all created lazily. Any table with no file in the source stays absent in the destination; it is not created empty (`Store::open` creates the eager tables on first open). The `migrating` guard also covers `read_shadows`, a fifth static reader the plan did not list.
**Why.** The merged code (`orch-store/src/lib.rs`) wins over the plan's list. Keeping a missing table absent keeps the source's exact shape and orch-store's existing open paths.
**Rejected.** Creating empty files for missing tables, which would change the directory's shape for no reason.
**Tag.** [default] · remind-me: mem_5e85306f0590427a871e0f1d06a35c3e
**Key.** lel:1354:table-list-14
**Source.** let-em-loose-expert, 2026-12-05; `crates/apps/rusty_orch/crates/orch-store/src/lib.rs` (file constants, `Store` fields, `read_shadows`). Corrects plan §2 and §4. Builds on D333.

## D382. #1354 slice 2: migrate and rollback refuse unknown files, rollback refuses the v1 `assignments.mmap`; `migration.json` contents

**Decision.** `rusty_orch store migrate` and `rollback` refuse a source directory that holds any file other than a known table, a `<table>.<suffix>` companion, `lock`, `migration.json` or a retired v1 file (`assignments.mmap.retired-*`, skipped and not copied). A table added to `Store` later without a migrate row is therefore refused, never left behind. Every name is checked before anything in the source is written. For `migrate`, the check accepts the v1 `assignments.mmap` and its unretired companions only while the v1 main file exists; these are the fold's inputs, folded after the check (D383). Stray v1 companions without their main file are refused by name. `rollback` refuses any v1 file. `migration.json` records the source path, the layout written, the orch-store crate version, the per-table record counts and, after a fold, `folded: {copied, retired_as}`.
**Why.** Failing closed: an unknown file means the build's table list is out of date, and skipping it would lose data at cutover. Rollback's legacy refusal keeps the v1 file out of every path but the fold. The crate version identifies the build that wrote the copy. All of it can be undone.
**Rejected.** Skipping unknown files with a warning (silent data loss at cutover). Migrating with the legacy file still present (the segment code would never see it, per D333 point 2, and its records would be lost to the new layout).
**Tag.** [default] · remind-me: mem_bcb9c791d03a412492ce9e6e5593d1b2
**Key.** lel:1354:migrate-source-check
**Source.** let-em-loose-expert, 2026-12-05; slice 2 work in progress, `crates/apps/rusty_orch/crates/orch-store/src/migrate.rs` (`classify`, `migration_json`). Plan §4 steps 2, 3 and 6. Builds on D333, D334 and D381. Updated the same day when slice 1 landed in the same draft PR (#2118): the interim "refuse the v1 file until slice 1" now applies to `rollback` only.

## D383. #1354 slice 1: the legacy fold runs in `store migrate`'s preflight, checks every factory, renames the v1 file main-first; `Store::open` keeps the read-through until slice 3

**Decision.** Slice 1 is built in the fold form (Q79 is still open), as a second commit in slice 2's draft PR #2118 (`orch-store/src/fold.rs`):
1. The fold runs only in `rusty_orch store migrate`. The order is: both locks taken and `dst` checked; then every source name classified, with the fold's inputs accepted (D382); then the fold; then the clean-close. So a refused source is left exactly as it was: no v2 record added, no v1 file renamed. `rollback` never folds, and it refuses a v1 file. (Amended 2026-12-06 after review comment 7459050161 on #2118, which found that the fold first ran before the classification and could leave a refused source already folded. A test now checks that a refused source keeps the v1 path, its bytes and the v2 bytes unchanged.)
2. Each goal with a v1 record and no v2 record is inserted into `assignments-v2`. Every goal's factory (the union of v1 and v2 ids) is read before and after through the same read-through function `Store` uses. Any difference is `Corrupt`, returned before anything is renamed.
3. The v1 main file is renamed to `assignments.mmap.retired-<UTC date>` first, then each companion `assignments.mmap.<suffix>` to `<retired>.<suffix>`, so the retired store still opens. A crash between renames leaves stray companions, which `migrate` refuses by name; no v1 store is ever opened without its companions. If the retired name is taken, the fold refuses with nothing changed. Nothing is deleted.
4. `Store::open` keeps the v1 read-through for directories that were never migrated. Slice 3 removes the map path, and the read-through with it.
5. The report and `migration.json` carry `folded: {copied, retired_as}`. `migrate` skips retired files; it does not copy them.
**Why.** This is the fold D334 E2 approved, done inside the approved design: one write path under the source lock, checked equal before anything is renamed, nothing deleted, and crash states that fail closed. A crash after the inserts and before the rename reads the same, and the next run copies nothing and renames. Keeping the read-through in `Store::open` avoids a refusal path that slice 3 would remove anyway. It refines D333 point 2: segment code still never sees a legacy table, because only a folded source is migrated.
**Rejected.** A separate fold command (needs a new public command beyond E1). Dropping the read-through in `Store::open` now (would refuse unmigrated live directories before the cutover, for no gain). Renaming companions before the main file (a crash could leave a v1 main file that opens without its companions). Deleting the v1 file (E2 says rename).
**Tag.** [default] · remind-me: mem_e95f2b084acb4662a4d114f23e33f28a
**Key.** lel:1354:legacy-fold
**Source.** let-em-loose-expert, 2026-12-05; slice 1 work in progress, `crates/apps/rusty_orch/crates/orch-store/src/fold.rs` and `migrate.rs` (draft PR #2118). Plan §3.1 and §4. Builds on D333 point 2, D334 E2 and D379. Merging still waits on #1649 and #1112, and running it on real state on Q79.

## D384. #1382 slice 5: call-log reason `key_unavailable`; rate-limit and body-limit refusals stay unlogged

**Decision.** Amends D366 item 5 (PR #2130, Codex review at 285da4c9):
1. **New reason `key_unavailable`.** `jwtAuth` answered 503 because the signing keys (JWKS) could not be obtained (`TokenError::Unavailable` in `agentgateway-auth` `authenticate`). Logged to `route.jsonl` only, identity fields null (the token wasn't verified), like the other pre-MCP refusals. The `jwt.authenticate` Err arm in `gateway.rs` `handle` maps by status first: 503 is `key_unavailable`; 401 with no `error` code is `no_token`; anything else is `bad_token`. D366's "`bad_token` (any other `jwtAuth` rejection)" no longer covers the 503.
2. **Not logged.** The rate limiter's 429 (already in D366 item 5) and every body-limit 413 (`extAuthz.includeBody` and the other body caps). A 413 body is over the bound and isn't held; D366 logs only a bounded body that parses as a JSON-RPC `tools/call`, and a truncated prefix is never parsed. The 500 for verified claims that aren't valid JSON isn't logged either.
3. **Contract doc.** `1382-token-slices.md` §2 item 5 **Reasons** adds `key_unavailable` to the pre-MCP list and names the unlogged refusals.
**Why.** A key-service outage is the gateway's fault, not the caller's; logging it as `no_token` or `bad_token` would have the witness blame an agent for an outage. It mirrors `revocation_unavailable` for D249's 503. A 429 or 413 never reaches a tool and has no verified identity or parseable call. Logging them would let a flood or an oversized body drive `route.jsonl` writes, and a failed write there refuses every call on the route (D366 item 6). The witness accounts for forwarded calls, and every one is logged.
**Rejected.** Logging the 503 as `bad_token` (D366's wording; hides an outage as a bad token). A generic `unavailable` shared with revocation (orch can't tell which service failed). Logging 429s with null identity (a flood fills the log, and a write failure takes the route down). Logging a 413 from the bytes read so far (a JSON prefix doesn't parse, and parsing a guess would log calls never made).
**Tag.** [default] · remind-me: mem_faf2f9eb5ed14272b30a92dfaf72fc90
**Key.** lel:1382:s5-call-log-key-unavailable
**Source.** let-em-loose-expert, 2026-12-07, answering the #1382 slice 5 thread on Codex's PR #2130 review. D366, D365, D249; `agentgateway-auth/src/lib.rs` `authenticate`, `bearer`; `agentgateway/src/gateway.rs` `handle`; `agentgateway/src/call_log.rs` `refused`, `tools_called`.

## D390. #1412: builders run `claude-agent-acp`; tokens_in counts all input

**Decision.**
1. **Adapter.** The builder ACP adapter moves from `@zed-industries/claude-code-acp` 0.16.2 (binary `claude-code-acp`, deprecated upstream) to `@agentclientprotocol/claude-agent-acp` (binary `claude-agent-acp`, 0.115.0 read, node >= 22). orch's `PROGRAM` (`builder/live.rs`), the toy-run script and the handshake helper use `claude-agent-acp`. Nano installs the package for his user on `ai` with `npm -g` himself (the host write is part of the option he chose); the script never installs it and records the version, as D197 item 5 does for the old package.
2. **Free check first.** The free handshake and free pass rerun against the new binary before any paid run, re-checking `currentModelId` against settings.json and D251's debug-log redirect against the newly bundled SDK.
3. **Usage (amends D187 item 2).** From the `session/prompt` result's `usage`: `tokens_in` = `inputTokens` + `cachedReadTokens` + `cachedWriteTokens` (the adapter's `inputTokens` excludes cache reads); `tokens_out` = `outputTokens`. When usage is absent the row stays 0 and `acp.log` says "usage not reported" (D187 item 2 otherwise unchanged). No schema change; telling unreported apart from 0 is still the later `builder_session` change D187 names.
**Why.** `claude-code-acp` 0.16.2 never sends `usage`, so every run showed 0; the renamed package does, and the old one is deprecated. Counting cached input keeps token totals comparable across runs whatever the cache hit rate (card reason).
**Rejected.** Switching but counting uncached input only (swings with the cache hit rate); staying on 0.16.2 (tokens stay 0); counting usage at the gateway (new gateway output); a store field for "not reported" now (schema change).
**Tag.** [stated] · remind-me: mem_ae9f21b5c6004f65adb51065f051d2df
**Key.** lel:1412:agent-acp-switch
**Source.** Nano, tap on option 0 "Switch, count all input tokens" ("I change orch and the scripts to claude-agent-acp; you npm-install it on ai; the free check reruns first. tokens_in includes cached input."), decision card `cmsg_014AqbZs58L565hMV2pFkCX5Bzk4mQktepE9LtFbqTonb6` ("Switch builders to claude-agent-acp so token usage gets reported?", posted 2026-12-07T07:16:27Z) in the #1412 thread `cmsg_014AqbZs58L565hMV2pFkCX57R3gYoTVeeXhtbHkCNdLh1`; decide record `cmsg_014AqbZs58L565hMV2pFkCX5JcktHdvRikhnnmVwMpbgtU`, 2026-12-07T07:18:16Z, `chosen_by` Nano's user id (the same id as D251's tap). Card and record read by let-em-loose-expert. The card was the expert's escalation of 2026-12-07 from the #1412 builder thread. Closes Q68; amends D187 item 2 and `1318-builder-launch-slices.md` §S5 `program`. Review, merge and the PR's other gates still apply; as with D368, the PR may need Nano to repeat the choice in his own words on GitHub for dottiusmaximus.

## D385. #596 Phase A closed: #708 `min_value` 800; Phase B value policy frozen (D307 weights, `value:1` arm, Q82 aging, Q86 gap order and rotation)

**Decision.** Phase A is closed after runs 1, 2 and 4 (`596-phase-a-result.md`). Run 3 halted before it measured anything.
1. #708's `min_value` is 800, the value p80 in all three valid runs (D75 Q1, D326). The 1-in-10 control sample below it turns on with it (D75).
2. The Phase B value policy is frozen as built:
   - the D307 weights, unchanged: stakes Low 1, Medium 2, High 4; reversible 1, irreversible 2;
   - the treatment arm runs `--policy value:1` (D324's N);
   - Q82: ValueDriven keeps its rounds-waited aging (rank = value × (1 + rounds waited)), held in memory per run (D324);
   - Q86: the gap definitions and first-match order of D346, and the rotation of D347.
3. Phase B can launch only when all of these hold. First, the holdouts are frozen (D37, #1236). Second, Nano has authorized the spend separately, as D38 requires: the ceilings ($200 in total, $25 per run, a pause to report if the first paired intent costs over $40) are planning limits and authorize no billed provider use. Nano's "OK for Phase B's paired runs" (D386) is that authorization, within those ceilings. Third, every provider a paired run calls passes ADR-0021 admission at launch: no nonzero configured rate, and for subscription CLIs the operator's machine-bound no-overage assertion and the host admission checks. Neither the ceilings, the spend OK nor this freeze bypasses admission or permits enabling credits or overages. Any change to a frozen item needs a new decision from Nano before or during Phase B (D36).
**Why.** p80 was 800 in every valid run. Only a width-1 shadow ever diverged (run 4: differ 3 of 30 rounds, about 14% of attempts held back), and at width 3 no round ever had more open claims than the width. Freezing everything at once fixes Phase B's pre-registration (D36). Whether that hold-back reaches the 20% token bar (design §4 rule 2) is what Phase B tests.
**Rejected.** "Close, freeze later" (`min_value` now, with a separate freeze decision for the weights, width, Q82 and Q86). "One more, bigger run" (Phase A stays open for a $0 run with more than 3 claims per round).
**Tag.** [stated] · remind-me: mem_2a0759034b1b4939ac1d4602d4fe0e0b
**Key.** lel:596:phase-a-closed-freeze
**Source.** Nano tapped option a, "Close and freeze all", on decision card `cmsg_014AqbZs58L565hMV2pFkCX5MF2N7mKq4QRtC9SE9CTgGb` ("Close Phase A now and freeze the Phase B value policy?"; consequence: "min_value 800 for #708; weights, value:1 arm, interim aging (Q82) and gap order (Q86) frozen. Phase B waits only on holdouts and launch."). Choice record `cmsg_014AqbZs58L565hMV2pFkCX5DxTC499Hrxa3dcMBEGEaWo` (2026-12-07T06:00:05Z, `chosen_by` Nano's account), #596 project thread `cmsg_014AqbZs58L565hMV2pFkCX54KGhRev8TsKjrryhFzqj1a`. Reviewers on GitHub cannot see decision cards, so the card is the reference. Closes Q82, Q86 and Q89. D36, D75, D307, D324, D326, D346, D347, D361, D374, D376.

## D386. #596 Phase B paired runs: Nano's separate spend authorization under D38, within its ceilings; ADR-0021 admission and no-overage checks still apply at launch

**Decision.** Nano authorized the spend for #596's Phase B paired runs. This is the separate spending authorization that D38 requires, within D38's ceilings: $200 in total, a $25 hard cap per run, and a pause to report if the first paired intent costs more than $40. For these runs it lifts D134's "no paid runs" and nothing else. It authorizes no other paid run.
It does not waive the ADR-0021 runtime gates. Every provider a paired run calls must pass admission at launch: v0 refuses any nonzero configured rate, and a subscription CLI needs the operator's machine-bound no-overage assertion and the host admission checks (`lens check`). The authorization does not permit enabling credits or overages. Phase B also still waits on the frozen holdouts (D37, #1236).
**Why.** D38's ceilings were planning limits "pending separate spending authorization". The thread had told Nano on 2026-11-30 and 2026-12-04 that Phase B's paid runs needed a fresh OK from him. He then gave it in his own words.
**Rejected.** Reading Nano's policy-freeze tap (D385) as a spend approval: Codex P1 on PR #2154, comment 4821591804.
**Tag.** [stated] · remind-me: mem_370e8ea1c30c49b5866ace61596d4b65
**Key.** lel:596:phase-b-spend-ok
**Source.** Nano, thread message `cmsg_014AqbZs58L565hMV2pFkCX59sMji24eU6p7ef4bYAuRan` (2026-12-04T20:06:54Z), #596 project thread `cmsg_014AqbZs58L565hMV2pFkCX54KGhRev8TsKjrryhFzqj1a`: "OK for Phase B's paired runs". Earlier agent messages in that thread had said Phase B needed his fresh spend OK: `cmsg_014AqbZs58L565hMV2pFkCX5CDrdzLkLhMgsAiUV9g82Fe` (2026-11-30) and `cmsg_014AqbZs58L565hMV2pFkCX58jh4FYeo8mM7byAh3TYhVu` (2026-12-04). Recorded late, on 2026-12-07, in answer to the Codex finding. D38, D134, ADR-0021 (`crates/apps/rusty_orch/docs/adr/0021-lens-runner-core.md`).

## D387. #1412 D362 item 6(iii): the first gateway builder run had no auth failure (no revert) but did not pass

**Decision.** Result of the first builder run through the gateway (agent-reported by the #1412 builder over Remote Control on `ai`, 2026-12-07 ~06:30-06:35Z): toy run task `toy-1412b`, binaries built from PR #2155 head 8f3090cf76b3, whose Rust code equals `main` f3706798c (S4 merged as #2141); Nano approved running from the PR (decision card `cmsg_014AqbZs58L565hMV2pFkCX5F1YjFm2BXdJtYpbB7iWwva`, caller-reported). Every gateway request authenticated (no 401, 403 or 5xx in the gateway journal); 4 requests completed (the CLI's Haiku 4.5 side calls) and 4 got a provider 404. Both builders ended `failed` about 30 s in, tokens 0, no candidate; `acp.log` reports the model `claude-sonnet-4-5-20250929`, claude-code-acp 0.16.2's built-in default, as unavailable. `tokens/revoked.jsonl` went 0 to 2 and the gateway saw both. Ruling:
1. **No revert.** (iii)'s fail condition, a 401 or auth failure, did not occur, so D166's root stays removed.
2. **(iii) is not yet passed.** It passes on the next run, after D388, whose builders complete model turns through the gateway with no 401 or auth failure. A stored candidate is not required. D101 is back in force for builders only then.
3. **If that run shows an auth or access failure** (401, 403, or a 404 for the model while that model is in effect, i.e. the session's `currentModelId` at `session/new` contains it), item 6's revert PR and the ask to Nano apply. A 404 for a model the session did not take (as in `toy-1412b` and `toy-1412c`) is a model-selection bug, not an auth failure.
4. **Separate finding.** The gateway logged 0 usage tokens even for completed requests; it is filed as its own follow-up, not part of (iii).
5. **Second run, `toy-1412c`** (agent-reported, RC on `ai`; Nano started it himself at ~06:46Z from combined commit aed03410d554: `main` + #2155 + #2159 + #2161 at 961d34dc1). The jail had `ANTHROPIC_MODEL=opus`, but both builders again asked for `claude-sonnet-4-5-20250929` and got a 404 about 30 s in: tokens 0/0, no candidate, the script printed `BUILDER FAIL`. The gateway showed 4 completed Haiku requests, 4 provider 404s, no 401, 403 or 5xx; `revoked.jsonl` went 2 to 4. Cause, from the adapter's code: claude-code-acp 0.16.2 sets the session model at `session/new` from `settings.json`'s `model`, or else the first model in its list, which overrides `ANTHROPIC_MODEL`. Ruling unchanged: no revert (no auth failure, and the explicit model never took effect) and (iii) not yet passed. The next run (`toy-1412d`, from 32c9b56f1e1d, Nano starts it) is the candidate pass under item 2.
6. **Third run, `toy-1412d`** (agent-reported, RC on `ai`; Nano ran it himself ~06:54:30Z to ~07:00Z from combined commit 32c9b56f1e1d: `main` + #2155 at 54c33e17c, #2159 at ce8b59c2b, #2161 at 862ca57ef). The handshake reported `session/new: currentModelId opus`. Both builders completed their turns on Opus 4.6 through the gateway in about 5 minutes, stored a candidate each (5 and 3), and their `acp.log`s end `[stop] end_turn`; the script printed `LAUNCH PASS` and `BUILDER PASS`. The gateway journal since 06:54:30Z shows 131 completed Opus 4.6 and 41 completed Haiku 4.5 requests and no 401, 403, 404, 5xx or warning; `revoked.jsonl` went 4 to 6. Usage still 0 (item 4). Ruling: item 2's condition is met in substance and no revert applies, but **(iii) is not yet passed**. D362 item 6 (ii) and (iii) bind the pass to a run on a recorded `main` sha (D197 item 1), and this run's Rust includes #2161's unmerged orch change; the card `cmsg_014AqbZs58L565hMV2pFkCX5NvhrgDB4dedL7XNWhZuwYn` approved running from #2155 only because its Rust equalled `main`. (iii) passes on the next toy run from a recorded `main` sha that contains #2155, #2159 and #2161, meeting item 2, recorded here with that sha. Counting `toy-1412d` without that run would waive D362 (ii)'s `main`-sha condition, which only Nano can do. **Met 2026-12-07 by `toy-1412f` from `main` 689818f0cc1e: (iii) passed, see D394.**
**Why.** (iii) exists to show the gateway replaces D166's login root for a working builder. A run in which every builder model call 404'd proved auth only for side calls, and the 404's wording ("may not exist or you may not have access to it") does not yet rule out an access cause.
**Rejected.** Treating (iii) as passed on auth alone (no builder completed a turn). Reverting after `toy-1412b` or `toy-1412c` (no auth failure occurred; neither run's 404 was for a model in effect). Counting `toy-1412d`, built from unmerged PRs, as the `main`-sha run (D362 (ii), D197 item 1).
**Tag.** [default] · remind-me: mem_a401886575af43b28e2ec4813c14475d (item 6 not yet added to it: remind-me pending)
**Key.** lel:1412:first-gateway-run-result
**Source.** let-em-loose-expert, 2026-12-07, answering the #1412 builder thread. D362 item 6; run facts agent-reported.

## D388. #1412: builders get the `claude-cli` provider's `model` through the session's `settings.json` and `ANTHROPIC_MODEL`

**Decision.** orch takes the `model` of the lens config's `claude-cli` provider (the toy config has `providers.claude.model = "opus"`) and names it twice: it writes `settings.json` `{"model": <model>}` into the session's `CLAUDE_CONFIG_DIR`, which holds only that file and still no login (amends D369 item 4), and it sets `ANTHROPIC_MODEL` to it in the builder jail env. `builder run` refuses before admission, with a clear error, when the config has not exactly one `claude-cli` provider with a `model` set. The free handshake script (#2155) writes the same file and stops unless `session/new` reports a `currentModelId` that contains the model. No new config key and no hardcoded model. The gateway route does not restrict models. Amended 2026-12-07 after `toy-1412c` (D387 item 5): the first version set only `ANTHROPIC_MODEL`; built in #2161 commit 862ca57ef and #2155 commit 54c33e17c.
**Why.** With no login in the jail (S4), the CLI's built-in default model 404s through the gateway. Reading the model Nano already configures keeps one source of truth, adds no config key, keeps builders on the Claude family (D64), and fails closed before a paid launch instead of 30 s in. claude-code-acp 0.16.2 picks the session model at `session/new` from `settings.json`'s `model`, else the first model in its list, and that choice overrides `ANTHROPIC_MODEL`; so `settings.json` is what takes effect for the session, and `ANTHROPIC_MODEL` keeps the CLI's own env path consistent with it. Checking `currentModelId` in the free handshake catches a model that did not take before a paid run.
**Rejected.** (a) a new `builders.model` key (a second place to set the same thing; can be added later if builders and the lens need different models). (c) hardcoding a model (goes stale, as the acp default did). A model allowlist on the gateway route (out of scope for #1412; the token already limits who calls). `ANTHROPIC_MODEL` alone (`toy-1412c`: the adapter overrode it).
**Tag.** [default] · remind-me: mem_598cdf3709c441e99cf7e56bd3cdf6bf
**Key.** lel:1412:builder-model
**Source.** let-em-loose-expert, 2026-12-07, answering the #1412 builder thread. D387; D64; `orch-lens` `LensConfig.providers`, `Builders`.

## D389. #1412: the toy-run script fails when no builder stored a candidate

**Decision.** Amends D197 item 6. The toy-run script prints each builder session's end state and token count. When the launch checks pass but no session stored a candidate, it prints `BUILDER FAIL` (not `LAUNCH PASS` alone) and exits non-zero. `LAUNCH PASS` keeps D197's meaning for the launch checks.
**Why.** `toy-1412b` printed `LAUNCH PASS` while both builders failed at startup. The script now also serves D362 item 6(iii), so a run with no working builder must not read as a pass.
**Rejected.** Leaving D197's "reported, not required" (hid this failure). Requiring every builder to store (a builder may fail on its merits).
**Tag.** [default] · remind-me: mem_335f56314694442e9d3b035c317ab0ce
**Key.** lel:1412:toy-run-candidate-check
**Source.** let-em-loose-expert, 2026-12-07, answering the #1412 builder thread. D197 item 6.
## D391. #723 slice 4: Factory `domains.json` maps tokens to full knowledge files plus standards

**Decision.** The first Factory `domains.json` (#723 slice 4, Factory PR) maps each domain token to the full `knowledge/*-expert.md` files and the matching `standards/*.md`, in the shape of `723-lens-composition-design.md` § Domain map. The slice-4 author picks the token set and the mapping, within these rules: every key is a gateway-valid segment (ASCII letters, digits, `.` `_` `-`; `agentgateway-mcp` `is_segment`), never `*`; every path exists in Factory; tokens that claims already use are covered (for example `ui` beside `gui`, mapped to the same files); an ambiguous token (for example `memory`: agent memory or RAM) maps only to what it means in claims. Known gap, accepted for now: every Factory knowledge file is 18 to 28 KB, over orch's `Limits::default().file_bytes` (8 KiB), and `lens run` always uses `Limits::default()` (`run.rs`), so orch drops every knowledge file from composed prompts (logged) and only standards compose. The gateway serves the full files as skill packs (64 KiB cap). The design's "Per-file cap: 8 KB (default, config)" has no config in the merged code. Whether orch prompts should carry knowledge is Q94.
**Why.** D271 [stated] makes a gateway pack exactly the files the map lists for a token, so the full files are what the gateway should serve, and they all fit its cap. The design's done check (two claims in different domains get different contexts) still holds through standards. Digests would be new authored Factory content, and a larger cap changes prompt size and cost, which Nano would notice, so that choice is left open rather than taken as a default. The map is plain JSON and reversible.
**Rejected.** Pointing the map at new short digests now (new content, and the gateway would serve digests instead of the experts). Raising orch's cap in this slice (an orch change to prompt cost; see Q94).
**Tag.** [default] · remind-me: mem_563c948152d943dea01381320365f6b1
**Key.** lel:723:domains-json-first-map
**Source.** let-em-loose-expert, 2026-12-07, answering the #723 slice 4 thread. `723-lens-composition-design.md` § Domain map and § Budget; D205, D207, D271; `crates/apps/rusty_orch/crates/orch-lens/src/compose.rs` `Limits`; `crates/apps/rusty_orch/crates/rusty_orch/src/lens/run.rs` (`Catalog::open(.., Limits::default())`); `crates/apps/rusty_agent_gateway/crates/agentgateway-mcp/src/skills.rs` `MAX_SKILL_FILE_BYTES`, `is_segment`. Factory sizes are as the caller reported them at Factory `cb023b2`.

## D392. #723 / Q94: composed lens prompts get Factory knowledge through short digests

**Decision.** Orch's composed lens prompts carry Factory knowledge through short digests. Factory adds one digest of 8 KB or less for each knowledge file `domains.json` maps, and the map lists it beside the full file under the same token. Orch composes the digest; the full file is over `Limits::default().file_bytes` (8 KiB) and is dropped (logged), as today. The gateway still serves both files in the token's skill pack (D271). Orch's code and `Limits` do not change. This answers Q94 (option a) and closes the known gap in D391; that entry's full-file mapping stands. Review and merge rules still apply to the Factory PR.
**Why.** It keeps prompts small and cacheable within the approved 32 KiB budget (`723-lens-composition-design.md` § Budget) and needs no orch change.
**Rejected.** b) Making `Limits` configurable and raising the per-file cap: prompts grow by about 25 KB per expert, so roughly one fits. c) Standards only, with lenses reading knowledge through the gateway on demand (today's behaviour).
**Tag.** [stated] · remind-me: mem_b0ef074b512b40e7943a9fae4b2fd7ed
**Key.** lel:723:knowledge-digests
**Source.** Nano tapped "Add short digests" (option 0) on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4BLX3zGjtZ6UMrZ7XB1fsjk` in the Let Em Loose project thread `cmsg_01WgyiM31RsSnZTgNuPX2VE4J8Y62t1GNjdXHjSxDhsEFx`, 2026-12-07T12:57:11Z (decide event `cmsg_01WgyiM31RsSnZTgNuPX2VE47tvXcQSidJv1vJWP7dCBkB`). Question: "How should lens prompts get Factory knowledge, given every file exceeds orch's 8 KB cap?" Option consequence: "Factory gets an 8 KB-or-less digest per mapped expert; orch composes the digest, the gateway still serves the full file. No orch change." The other options were "Raise orch's cap" and "Standards only". Relates to D205, D207, D271, Q94.

## D393. #723: where Factory digests live and how big they are

**Decision.** Inside D392: (1) A digest lives at Factory `knowledge/digests/<expert-stem>.md`, with the same stem as its full file. (2) It keeps Factory's frontmatter rule (`name` equals the file stem) and adds `digest_of: knowledge/<stem>.md`. It stays generic, so the leak check applies. (3) `domains.json` lists it in the same token's `knowledge` list, right after its full file. (4) Each digest is at most 4 KiB (4096 bytes, frontmatter included). (5) `tools.check` enforces all of this. Today `check_domain_map` requires a mapped file's parent to be exactly `knowledge/`, and `catalog_files` globs only `knowledge/*.md`. So the check must also accept `knowledge/digests/`, run the frontmatter and leak checks on `knowledge/digests/*.md`, check that `digest_of` exists and is mapped under the same token, and check the size cap. Orch and the gateway accept the subpath as it is (`check_location` takes `/`-separated segments).
**Why.** A subfolder keeps digests apart from the experts and needs one small check change. The frontmatter rule is Factory's own (`factory/CLAUDE.md`), and keeping it costs a few dozen bytes; dropping it would change a Factory repo rule. On the size: `Draft::fit` counts only composed sections against `total_bytes` (32 KiB). The domain pack may take 8 KiB and the three standards take about 6.3 KiB. 13 of the 34 tokens map two experts, so a claim with 2 or 3 domains can select 4 to 6 digests. At 4 KiB most such claims fit, and any overflow drops the last knowledge file first (logged). At 6 KiB, digests alone could reach 36 KiB.
**Rejected.** `knowledge/<stem>-digest.md` beside the experts (it mixes digests into the expert listing). Digests with no frontmatter (it breaks Factory's rule). A 6 KiB cap (see Why).
**Tag.** [default] · remind-me: mem_c6bb6cdf13df4dfc8493652780d8bb1e
**Key.** lel:723:digest-layout-and-size
**Source.** let-em-loose-expert, 2026-12-07, answering the #723 slice 4 thread. Factory `tools/check.py` (`GENERIC_DIRS`, `catalog_files`, `check_domain_map`), Factory `CLAUDE.md`, and Factory `domains.json` at `92af6a4` (branch `claude/723-domains-map`); `crates/apps/rusty_orch/crates/orch-lens/src/compose.rs` (`Limits`, `Draft::size`, `Draft::fit`); `crates/apps/rusty_agent_gateway/crates/agentgateway-mcp/src/skills.rs` `check_location`.

## D394. #1412 D362 item 6(iii) passed: `toy-1412f` from `main` 689818f0cc1e completed builder turns through the gateway with no auth failure

**Decision.** D362 item 6(iii) is **passed**, closing the condition D387 item 6 left open. Run facts (agent-reported by the #1412 builder over Remote Control on `ai`, 2026-12-07 ~21:08-21:10Z): Nano installed and started toy run `toy-1412f` himself, from recorded `main` 689818f0cc1efb72b622f824dcff4c02f5afe425 (merge of #2172; it contains #2155, #2159, #2161, #2171 and #2178, checked here with `git merge-base --is-ancestor` and `git log --merges`), with `1318-toy-run.sh` unmodified and binaries in `/opt/lel/689818f0cc1e/bin`. The free checks passed (`session/new: model currentValue opus`, handshake ok, login shell in the jail, jail net: outside `ENETUNREACH`, gateway 401 without a token). Both builders completed their turns on Opus 5.5 through the gateway in about 70 s; the script printed `LAUNCH PASS` and `BUILDER PASS` (D389). `sessions.jsonl`: n1 stored candidate 3, tokens_in 184084, tokens_out 8285; n2 stored candidate 5, tokens_in 234748, tokens_out 8162 (adapter usage, D390). The gateway journal since 21:08:15Z shows 20 completed requests, all Opus 5.5, and no warning, error, 401, 403, 404 or 5xx; `revoked.jsonl` went 6 to 8 (both session tokens revoked at the end). Both builders read `INTENT.md` (D352) and ran shell and tests in the jail (D351). Consequences:
1. **No revert.** D166's read-only `~/.claude` root, as D251 delivered it, stays removed (D362 item 6, D387 item 1).
2. **D101 is back in force for builders** (D362 item 6): no provider login enters a builder jail; the gateway holds it.
3. **Follow-ups, not part of (iii)** and not open questions (each is a bug or a finding for the #1412 builder to file, with no design choice for Nano yet): (a) a builder reported that a heredoc write left files empty in the jail, cause unconfirmed; (b) `git` fails in the builder worktree because its `.git` points to a repository outside the jail's roots; (c) the gateway still logs 0 usage tokens per request (D387 item 4 stands; session usage comes from the adapter, D390); (d) the two builders disagreed on whether `DIR` may itself be a symlink (one follows it, the other refuses), a toy-task spec gap, not a jail or gateway fault. If fixing (b) means a new read or write root for the repository's git dir, that widens the jail and goes to the expert first.
**Why.** D387 item 6 set the pass condition: a toy run from a recorded `main` sha containing #2155, #2159 and #2161 whose builders complete model turns through the gateway with no 401 or auth failure (item 2), recorded here with that sha. `toy-1412f` meets every part, and D362 (ii)'s `main`-sha condition holds without a waiver.
**Rejected.** Holding (iii) open until (a) to (d) are fixed: none is an auth failure or touches the gateway's login path, which is what (iii) tests. Raising (a) to (d) as open questions now: none needs Nano's judgement yet.
**Tag.** [default] · remind-me: mem_49868f404fa448588ea916fd4bbb6343
**Key.** lel:1412:run-6iii-pass
**Source.** let-em-loose-expert, 2026-12-07, answering the #1412 builder thread; run facts agent-reported (remind-me fact mem_f8cf5ed104ed4e09b35c1f8327f0a178), not Nano's words. D362 item 6, D387 items 1, 2 and 6, D166, D251, D101, D197 item 1, D351, D352, D389, D390.

## D395. #1635: prerequisites may add optional fields to the stored `builder_session` under v1

**Decision.** Asked "May the #1635 prerequisites change the stored builder session format, and how?", Nano chose "Additive optional fields, v1 tag". **Superseded** the same day by D396: this is technically impossible, because `builder_session` is positional bincode (`orch-store` `builder_sessions.rs`, `record.rs` header), so optional trailing fields under v1 cannot decode old rows.

**Why.** Nano picked the smallest apparent change before the encoding limit was known.

**Rejected.** Not applicable (superseded).

**Tag.** [stated] · remind-me: mem_918a35bb65574db1be281ce956f5101c

**Key.** lel:1635:builder-session-additive-v1

**Source.** Nano, tap on the decision card `cmsg_014f6o52E2iAAAgMm9v8hh1wMFAsoLjLX7Zb1N7CJviQQZ` in the "Build agent block re-run via orchestrator" project thread (member `user_017VLiNhKozoDrKfnzzxWqhg`), 2026-12-07T21:12:30Z. `1635-agent-block-rerun-design.md` § 4 and § 6 step 0b.

## D396. #1635: the launch fence is stored in a new `builder_launch` table with its own v1 tag

**Decision.** Asked "Positional encoding can't take optional fields under v1. Which stored form for the launch fence?", Nano chose "New sidecar table, own v1 tag": a new `builder_launch` table, tag `rusty_orch::BuilderLaunchRecord::v1`, beside `builder_session`, which and whose rows stay untouched; no migration. Supersedes D395. Design § 4's "no store or schema change" was wrong and is corrected in `1635-agent-block-rerun-design.md`. This is approval of the new table only (D66/D177 item 3 style). It is not approval of the design as a whole or of any paid run (D25).

**Why.** Old rows stay readable and nothing migrates, and optional trailing fields are impossible in the table's positional encoding.

**Rejected.** Additive optional fields under the v1 tag (D395; cannot decode old rows). A `builder_session` tag bump with migration was not chosen.

**Tag.** [stated] · remind-me: mem_60e33e803b3746e2b3f0902559663f77

**Key.** lel:1635:builder-launch-sidecar

**Source.** Nano, tap on the decision card `cmsg_014f6o52E2iAAAgMm9v8hh1wRMMYQwxnAdTuyU7XT8xjKF` in the "Build agent block re-run via orchestrator" project thread (member `user_017VLiNhKozoDrKfnzzxWqhg`), 2026-12-07T21:16:19Z. D66, D177; D332; `1635-agent-block-rerun-design.md` § 4, § 6 step 0b.

## D397. #723: `lel.manifest.json` v1 answers

**Decision.** Nano confirmed six answers to the open questions in `docs/projects/ai-env-manager/lel-manifest-spec.md` (PR #2210), the manifest piece of D186:
1. Model bindings stay in Factory `lens.json` only. The manifest has no per-project override of a lens's `models`.
2. The optional `tools` field is dropped from manifest v1. This narrows D186's "adds tools" until `ToolRequest` has a caller; a later version can add it.
3. The check does not compare budget `prompt_bytes` with a provider's `context_tokens`.
4. The shared check crate `ai_env_manifest` lives under Ai Env Manager (`crates/apps/ai_env_manager/crates/`), and `rusty_orch` depends on it. The coordinator relayed that Nano approved this app-to-app dependency edge; Nano's own attributable act is his tap on the decision card that chose "Allow this one edge in the check" (a named CI exception for `rusty_orch` -> `ai_env_manifest`, see Source). That covers this one edge and its CI exception only. It is not authority to implement, merge or roll out; other dependencies stay ask-first, and Ai Env Manager D56 holds the same approval.
5. A lens not listed in the manifest gets no knowledge: its lens prompt and `DOMAIN.md` only. This is stricter than today's behaviour.
6. No manifest-path flag or env var for now; the manifest is read from the repo root only.
Build shape (a plan, not a decision; review and merge rules still apply): `aienv manifest check` in `ai_env_cli`, and a `ManifestSource` port with one confined-file adapter (placed in `rusty_orch`, Ai Env Manager D55) that runs the same check at load and fails closed, in small stacked PRs.
**Why.** Bindings already live in `lens.json`, so a second place would only duplicate them. `tools` has no consumer yet. The composer already drops sections to fit a window at run time, and bytes per token is a guess. The schema owner is Ai Env Manager, so the parser belongs there. Strict "unlisted gets no knowledge" makes the manifest the single place that grants knowledge. A path option waits for a second consumer.
**Rejected.** A per-project `models` override in the manifest; keeping the optional `tools` field; a bytes-vs-tokens check; the orchestrator lens crate owning the parser with `aienv` depending on it; letting an unlisted lens keep loading every mapped domain; a flag or env var for the manifest path.
**Tag.** [stated] · remind-me: mem_01adca48a3dd469a9a17a8bb2366cdd5
**Key.** lel:723:manifest-v1-answers
**Source.** Nano, "confirm", Let Em Loose project thread message `cmsg_01WgyiM31RsSnZTgNuPX2VE4CTdcQmrPNFddZUPF1tDp3y`, 2026-12-07T18:50:09Z (author Nano, checked with `read_messages_by_id`), answering the coordinator's relayed list of the six questions in the spec's § Open questions (a bare word; the list is the coordinator's, not Nano's). For item 4, Nano's own act is a tap on decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4PEeTHmeboMmWgN7EBKGVMh` in the same thread, 2026-12-07T19:08:32Z, option "Allow this one edge in the check". Ai Env Manager logs the same answers on its side (remind-me `mem_706f352822564180bb17fb905a6e048b`, which cites a different thread message, `cmsg_01RVuCvaAKACFd2E9mQqpo6uDK85g8EZLcKW6CQ8x7DPPP`; both are Nano's answers on 2026-12-07). Amends D186 (item 2); relates to D205, D207, D391 to D393.

## D398. #1635: re-running an ended agent block starts from the card (`rusty_orch builder rerun`); no long-lived orch owner process

**Decision.** Asked "Which process should own re-running an ended agent block on card #1635?", Nano chose option A, "Re-run starts from the card". A new `rusty_orch builder rerun` command admits a fresh session from the card and its profile through the existing atomic admission (`orch_lens::builder::admit`) and the launch fence (D396). The old block stays archived and labelled. No long-lived orch process owns ended blocks, and orch holds no keys while idle. D338 (agent blocks re-run through orch and the profile) and D332 (ask resume or clean) stand. Consequence: the mux's `RerunRequested` relay (design § 6 step 1) needs an owning connection to deliver to, so #2183's relay target needs a configured supervisor hook; until one is configured the mux refusal that points to the card stays. This is not approval of the design as a whole or of any paid run (D25).

**Why.** It reuses atomic admission and the launch fence, changes no archive lifecycle, and holds no tokens while idle.

**Rejected.** A long-lived orch owner process that keeps ended blocks held and owned so the relay has a listener (reverses archive-closes-block and holds orch keys while idle). Leaving it as is until #1320's loop is approved (no re-run command built).

**Tag.** [stated] · remind-me: mem_585344d58482428ba598e04d6da9584e

**Key.** lel:1635:rerun-owner-process

**Source.** Nano, tap on option A of the decision card "Which process should own re-running an ended agent block on card #1635?", message `cmsg_014f6o52E2iAAAgMm9v8hh1wSS6x2FTAPL1AqGDk9WBteB` in the project thread, 2026-12-08T01:51Z (card text checked with `read_messages_by_id`; the tap record id was not passed, the caller reports the platform wrote the tap as Nano's own). D332, D338, D396; `1635-agent-block-rerun-design.md` § 1 and § 2. Nano confirmed this choice as his own directly on 2026-12-08 (AskUserQuestion answer "Yes, both mine", Claude Code session session_017VLiNheFXTuFS2ZHyKdugS; remind-me mem_e3f816f1e83c45d8a5907bb3a471fcb5).

## D399. #1635: the mux relays an ownerless agent block's re-run to an opt-in keyless standing watcher that execs `rusty_orch builder rerun`

**Decision.** Asked "How should an ended agent block's re-run request reach `builder rerun`?", Nano chose option A, "Standing watcher, mux relays". A small keyless, opt-in standing watcher (in the style of `rusty-mux-ctl own`, run by the user or systemd) registers with the mux as a supervisor. The mux relays `RerunRequested` for an agent block with no owner to it, and the watcher execs `rusty_orch builder rerun`. The watcher holds no orch credentials and is opt-in per machine. It needs a new mux wire change, a one-time `supervisor` registration kind; Nano's tap approves that as the direction, and the exact wire shape is still to design and flag on the PR. The mux never calls a service, orch stays the only executor, and no keys are held while idle. This replaces the "configured supervisor hook" wording in D398 and in design § 1, § 2 and § 6 step 1; that decision otherwise stands. Until a watcher is registered the mux refusal that points to the card stays. This is not approval of the design as a whole or of any paid run (D25).

**Why.** It is the only option that keeps the mux a relay and orch the only executor, with no keys held while idle.

**Rejected.** The mux spawning a configured command (`rerun_hook`): smallest change, but the mux becomes a launcher, against "the mux never calls a service". No hook now: `builder rerun` stays a CLI and the refusal stays until #1320's loop is approved.

**Tag.** [stated] · remind-me: mem_d427f431300c4630b6ff05afc5241e7c

**Key.** lel:1635:rerun-supervisor-watcher

**Source.** Nano, tap on option A of the decision card "How should an ended agent block's re-run request reach `builder rerun`?", message `cmsg_014f6o52E2iAAAgMm9v8hh1wVUv3tohs4gW89bPgXaDYPq` in the project thread, 2026-12-08T02:16Z (card text checked with `read_messages_by_id`; the tap record id was not passed, the caller reports the platform wrote the tap as Nano's own). Refines D398; D332, D338; `1635-agent-block-rerun-design.md` § 1, § 2, § 6. Nano confirmed this choice as his own directly on 2026-12-08 (AskUserQuestion answer "Yes, both mine", Claude Code session session_017VLiNheFXTuFS2ZHyKdugS; remind-me mem_e3f816f1e83c45d8a5907bb3a471fcb5).

## D400. #1635: `rusty-mux-ctl supervise` passes the requester to COMMAND, does not validate the card, and runs one re-run per block at a time

**Decision.** The standing watcher of D399 (PR #2236) makes no trust decision and validates nothing; it hands each `RerunRequested` to COMMAND and orch decides. (1) Besides `RUSTY_MUX_BLOCK`, `RUSTY_MUX_CARD` and `RUSTY_MUX_RESUME` it sets `RUSTY_MUX_PRINCIPAL` and `RUSTY_MUX_CLIENT` from the request (empty when absent). It does not filter requests by account: the mux's `terminal.rerun` gate (lease holder, rusty_term handoff D640) is design § 3's "key shown only to a lease holder". (2) The card is passed through as given (environment, no shell); orch's `--claim` parse and `check_rerun` refuse a malformed or unknown claim. (3) One live run per block: while a block's run has not ended, another request for it starts nothing and prints `rerun-skipped`. This is not approval of any paid run: starting a paid `rusty_orch builder rerun` through `supervise` stays on the ask-first list (D399, D25).

**Why.** Keeps the watcher keyless and policy-free (D399: orch is the only executor). The requester is the input orch needs to tell a human re-run from an agent's (D33: over budget, an agent's is refused and a human's becomes an inbox escalation; design § 2 step 3). Orch already parses and checks the claim, so a second format check would only duplicate it. Repeated keypresses must not stack paid runs. All three are reversible.

**Rejected.** Accepting only requests from the server's own account in `supervise` (a trust decision in the watcher, and it would drop lease-holding humans the design allows); a claim-id format check in `supervise`; queueing or running every repeated request.

**Tag.** [default] · remind-me: mem_207409349f58497d9d2d2adb1a47b425

**Key.** lel:1635:supervise-request-handling

**Source.** let-em-loose-expert, 2026-12-08, review questions on PR #2236. D399, D33, D25; `1635-agent-block-rerun-design.md` § 2 step 3 and § 3; rusty_term handoff D640, D641; `rusty_orch` `builder.rs` `check_rerun`.

## D401. #1382 slice 5: PR C is the orch call-log verifier and host findings; the ACP mismatch evidence splits to PR C2

**Decision.** Inside D367 item 4, PR C builds orch's own verifier for the gateway call log and posts the head per session and denials as host `finding`s (C-R13). The ACP `session/update` mismatch as `cited` `counter` evidence (Q92 option a, a `witness` roster role) is PR C2. Q92 stays open and C2 waits on Nano's answer.

**Why.** The verifier and findings need only the host principal. The mismatch needs a new roster role and credential, which Nano has not chosen.

**Rejected.** One PR with both (it builds Q92's interim option a before Nano answers).

**Tag.** [default] · remind-me: mem_1c7b4bccf65441adbda74b49bb68eb88

**Key.** lel:1382:s5-pr-c-split

**Source.** let-em-loose-expert, 2026-12-08, answering the #1382 PR C build thread. D367 item 4, D365, OPEN_QUESTIONS Q92.

## D402. #1382 slice 5 PR C: `rusty_orch builder run|rerun` gets an optional `--call-log <dir>`; orch posts the witness after the result is saved, only after the token is revoked and teardown confirmed, best effort

**Decision.** Nano chose "Optional flag". `rusty_orch builder run` and `builder rerun` take `--call-log <absolute dir>`, the gateway's `lelPolicy.callLog` directory (D366). Unset, there is no witness and the builder runs unchanged. Set, orch reads `<dir>/<jti>/<session>.jsonl` and `.head` with its own verifier and posts the call-log head per session and the denials as host `finding`s (D401, C-R13). It runs once, after the session's result is saved and not in `Live::let_go` (review of PR #2255): orch revokes the token first and reads or posts nothing if the revocation fails, and it reads only once the cgroup is confirmed empty and the holder is gone, otherwise it reports the skip. Revocation is not a sealed log: the gateway writes a session's `.head` when it ends that session after reloading the revoked list, so a head read at once can still be unsealed, and the finding says so. Posting is best effort: a missing, unsealed or unverifiable log, or a failed post, is reported and never changes the run's verdict or end path. This is the flag D199's ask-first gate covered for PR C. No new executor and no BBP schema change.

**Why.** The card's reason: smallest surface, nothing existing breaks, and it can become required later.

**Rejected.** Required flag (every builder run and the toy-run script must name the dir, like `--gateway` and the token flags in D368). No flag with a fixed `<--state>/call-log` path (a hidden coupling with the gateway's `callLog` setting).

**Tag.** [stated] · remind-me: mem_a7dad1ae85b448a699f2d5099c99d573

**Key.** lel:1382:s5-call-log-flag

**Source.** Nano chose option 0 "Optional flag (recommended)" on hearthbot decision card `cmsg_01WgyiM31RsSnZTgNuPX2VE4P9QxPvCLtpQ9tJxLfhdZy1` ("Add a --call-log flag to rusty_orch builder run so orch can read the gateway call log?") in project thread `cmsg_01WgyiM31RsSnZTgNuPX2VE4TWqcyQY7Qty4p7yGHAzqJu`. The tap was recorded as a wake trigger by user `user_017VLiNhKozoDrKfnzzxWqhg` at 2026-12-08T19:16:33Z, relayed by the caller; the expert read the card text, not the tap record. D401, D367 item 4, D366, D199, D368.

## D403. #1635: a one-shot `rusty_orch builder reconcile` command and an additive mux idempotency-key field on `own.launch` are approved (reported)

**Decision.** Asked "May #1635 add a one-shot `builder reconcile` command and the mux idempotency-key field?", Nano chose option A, "Approve both". (1) A one-shot `rusty_orch builder reconcile` command runs the launch reconciler's effects (design § 6 step 0 and 0b): release the BBP slot, revoke recorded credentials, release the claim hold, and look the launch up in the mux. It is run once per invocation: no loop, no new long-lived process, and #1320's loop stays unapproved. (2) An additive mux wire field on `own.launch` carries the row's `(session, generation)` idempotency key, which the mux stamps on the block it creates, so a `running` row with no bound block can be resolved without launching twice. The mux field takes its own mux-pack decision id, allocated on the rusty-term-expert side, and the exact wire shape still needs Nano's D27 wire review on its PR. This is not approval of the design as a whole or of any paid run (D25). No earlier `[default]` entry existed for the pending key `lel:1635:reconciler-effects-library-first`, so nothing is superseded.

**Why.** Both are additive, the command adds no long-lived process, and without the field a crashed open stays unresolved (the reason on the decision card).

**Rejected.** Command only, no mux field (stuck `admitted` launches are ended, but a `running` row with no block is left alone and the gap is documented). Library only for now (effects behind existing ports, no CLI or wire; revisit with #1320's loop once approved).

**Tag.** [stated] · remind-me: mem_01718bab0037433eaa7c2062945bc2ed

**Key.** lel:1635:reconciler-command-and-mux-key

**Source.** Nano, tap on option A of the decision card "May #1635 add a one-shot `builder reconcile` command and the mux idempotency-key field?", message `cmsg_014f6o52E2iAAAgMm9v8hh1wJT7vFUvCaZLvMvJEWSbFoo` in the project thread, 2026-12-08T17:06:25Z (card text checked with `read_messages_by_id`; the tap record id was not passed, the caller reports Nano tapped it). Relayed approval: reported, not independently verified by this record. Builds on D396, D398, D399; D27; `1635-agent-block-rerun-design.md` § 6 step 0 and 0b.

## D404. #1635: the `builder_launch` record gains a `keyed` flag (new v2 tag); a keyed opened row with no block under its key may be aborted, an unkeyed one never (v2 tag was the historical proposal; shipped as a keyed sidecar table, #2257)

**Decision.** Asked "Add a keyed flag to the builder launch store (new v2 tag) so the reconciler can tell old launches?", Nano chose option A, "Add the keyed flag (v2 tag)". The `builder_launch` record (D396's table) gains a `keyed` flag under a new schema tag v2; v1 rows read as unkeyed. The reconciler (D403) may abort an opened row that has no block under its key, past `open_by`, **only if the row is keyed**. An unkeyed opened row (a launch recorded before launch keys existed, or one paused before its mux open) is left as it is and never aborted on absence; only a never-opened session is aborted, as in PR #2254. This is a store schema change to a table with its own tag, approved here; it does not touch `builder_session`. Storage superseded as reported (relayed, not independently verified): Nano's later tap "Small keyed sidecar table" (2026-12-08T19:47:59Z) chose a separate keyed table with its own v1 tag instead of a v2 tag on `builder_launch`; the keyed-only abort rule above is unchanged and ships in #2257. Not approval of the design as a whole or of any paid run (D25).

**Why.** Codex's review of PR #2254 found that a launch recorded before keys existed has no block under its key, so absence cannot prove it is dead and aborting would end a live run. Only a stored flag tells the two apart safely.

**Rejected.** No store change, never abort on absence: reconcile would abort only unopened sessions and bind ended blocks, and an opened row with no block would stay stuck for a human, with no migration.

**Tag.** [stated] · remind-me: mem_29d7fd7b3a9b4d6cbdb5f02f7c67a621

**Key.** lel:1635:builder-launch-keyed-flag

**Source.** Nano, tap on option A of the decision card "Add a keyed flag to the builder launch store (new v2 tag) so the reconciler can tell old launches?", message `cmsg_014f6o52E2iAAAgMm9v8hh1wQwbah8w79mFrd9eZfg2Mjf` in the project thread, 2026-12-08T19:44:36Z (card text checked with `read_messages_by_id`; the tap record id was not passed, the caller reports Nano tapped it). Relayed approval: reported, not independently verified by this record. Builds on D396, D398 and D403; `1635-agent-block-rerun-design.md` § 6 step 0 and 0b.

## D~lel:1354:switch-approved. #1354: Nano approves slice 3, the switch to segment stores (E3); merging still waits on #1649, #1112 and the rehearsal report

**Decision.** Nano approves `1354-orch-store-segments-plan.md` §8 E3: slice 3 (§3.3: `Store::open` and the static readers on the engine's segment stores, `StoreError::NeedsMigration` for an old-layout or mixed directory) may be built and merged, and is deployed by the §6 steps. This closes the last of D334's asks (D25, E1, E2, now E3). It answers E3 only. In the expert's judgement it does not settle:
1. **#1649 and #1112.** D379 ("nothing merges until #1649 and #1112 land, or Nano says so") and plan §1 stand. The message he answered listed them as separate waits next to "your yes on the switch", so the yes does not waive them. Building slice 3 now as an unmerged PR is within this yes and D379's reasoning (reversible, no real data).
2. **The rehearsal report.** Plan §8 said E3 is asked again when the PR is green, with the rehearsal report. His yes answers the question early; the report (§6 step 3, from the slice 3 build on a throwaway copy) still goes to him with the green PR before merge, unless he waives it.
3. **#2111** (engine: preserve the source on a failed reverse migration, reject overlapping prefixes) no longer waits: PR #2143 fixed it, merged 2026-12-07 (`507f2046`). The GitHub issue is still open and needs closing with a pointer to #2143.
4. **Q79** does not gate the merge. The fold runs in `store migrate` only if the v1 file is there (D334 E2, D383); Q79's read-only `ls` is answered by §6 at the latest.
5. **Running §6 on BaileyAi** (drain, back up, rehearse, migrate, swap, flip, check) is Nano's step. Agents run nothing on real state (plan §7).

**Why.** The plan held slice 3 for Nano's yes (E3), and he gave it. The other waits come from [stated] entries and the approved plan, and his words do not reach them.

**Rejected.** Reading "yes on the switch" as a yes to merge before #1649 and #1112 land (it would reverse D379 without his words). Reading it as approval to run §6 by an agent.

**Tag.** [stated] · remind-me: mem_02fe7a060f37477093a48b9234a4b2e5

**Key.** lel:1354:switch-approved

**Source.** Nano, hearthbot thread `cmsg_014AqbZs58L565hMV2pFkCX5S4g4jA2E5UrKCi3fXCoAdh`, message `cmsg_014AqbZs58L565hMV2pFkCX5Vf6Cm8MQy7aCfFHNPoyMpF` (author Nano, `user_017VLiNhKozoDrKfnzzxWqhg`), 2026-12-08T19:42:50Z, verbatim "yes on the switch". It answers the agent's message `cmsg_014AqbZs58L565hMV2pFkCX5Wo8G9ypNDWUn8fD4ruqZTF` (19:25:36Z): "slice 3 waits on #1649, #1112, #2111, Q79 and your yes on the switch." The expert read both bodies. Plan §1, §6, §7, §8 E3; D334, D379, D383. Note: slices 1 and 2 merged as PR #2118 on 2026-12-07, before #1649 and #1112, against D379.

## D~lel:1354:switch-defaults. #1354 slice 3: static readers open segments under the dir lock; old layout detected by file name before any open; `Store::revision` returns `Result`

**Decision.** Implementation choices in slice 3 (plan §3.3), inside the approved E3 (D~lel:1354:switch-approved):
1. **Static readers.** They call `open_segments` while holding the orch directory `lock`. There is no read-only segment reader; adding one is an engine public API change (ask-first), so it is not added. Read-only tests ignore `<file>.hint-*` files, which the engine may write on close (housekeeping, no record; plan §3.3).
2. **Old-layout detection.** `Store::open` and the static readers return `StoreError::NeedsMigration(dir)` when the directory holds the v1 `assignments.mmap` or any known table's `<file>.records`, checked before any table is opened. The engine's `DurabilityError::NeedsMigration` maps to the same error as a backstop.
3. **Store API and tests.** `Store::revision` returns `Result`, so an engine `Corrupt` surfaces as `StoreError::Engine` (plan §3.3). `Store`'s v1 read-through is gone; only the fold reads v1. Tests build map-layout fixtures by writing a segment store and running `to_map`.

**Why.** No new engine API. Checking names before any open leaves an old-layout directory exactly as it was. The engine mapping catches a case the name check misses. Fixtures made through `to_map` exercise the real reverse path.

**Rejected.** A read-only segment opener in the engine (public API change). Detecting the layout by opening a table and catching the engine error alone (the open may already have written housekeeping files into an old-layout directory).

**Tag.** [default] · remind-me: mem_1075b7b174234abbaf8491ae2b6b9f4c

**Key.** lel:1354:switch-defaults

**Source.** let-em-loose-expert, 2026-12-08; slice 3 working tree, `crates/apps/rusty_orch/crates/orch-store/src/lib.rs` (`StoreError::NeedsMigration`, `revision`, engine error mapping). Plan §3.3. Builds on D333 (point 4) and D381.

## D~lel:1354:merge-before-1649-1112. #1354: slice 3 merges once CI is green and Nano has the rehearsal report, without waiting for #1649 or #1112 (supersedes D379 for slice 3)

**Decision.** Slice 3 of `1354-orch-store-segments-plan.md` (PR #2258, the switch to segment stores) may merge once its CI is green and Nano has sent the §6 step 3 rehearsal report. It no longer waits for #1649 (server backup and metrics) or #1112 (phase M). This supersedes D379's merge hold for slice 3 only, and point 1 of D~lel:1354:switch-approved. It changes nothing else: review and merge rules still apply (agents never queue or merge; dottiusmaximus queues), and §6 on real state is still Nano's step (plan §7).

**Why.** #1112 is parked with no PR, so waiting could hold the switch indefinitely, and neither card changes orch-store's code. The rehearsal report stays as the check on real-shaped data.

**Rejected.** Keep waiting for both cards (D379). Waive #1649 only and still wait for #1112.

**Tag.** [stated] · remind-me: mem_e758bb40f46745c4b0c82e53296481a0

**Key.** lel:1354:merge-before-1649-1112

**Source.** Nano, hearthbot decision card `cmsg_014AqbZs58L565hMV2pFkCX546guZXap1UJWv5HNnWERCE` in thread `cmsg_014AqbZs58L565hMV2pFkCX5S4g4jA2E5UrKCi3fXCoAdh`, question "Merge slice 3 before #1649 and #1112 land?". The tap record `cmsg_014AqbZs58L565hMV2pFkCX5UrQ9FMX7LDaPK8RjjjjYB5` (2026-12-08T20:08:32Z, `chosen_by` `user_017VLiNhKozoDrKfnzzxWqhg`, option_index 1) chose "Merge once green + rehearsal in": "Merge after CI is green and you've sent the §6 step 3 rehearsal report; neither card changes orch-store's code." Other options: "Keep waiting (D379)", "Waive #1649 only". The expert read the card and the tap record. Supersedes D379 (slice 3 only) and D~lel:1354:switch-approved point 1; plan status, §1, §3.3, §8 E3.
