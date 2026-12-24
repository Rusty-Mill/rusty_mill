# Millwright: roadmap

Thirty milestones across six workstreams and five phases. Workstreams run in parallel
inside a phase; phases run in order. No dates until Nano has answered the Phase 0
questions and set priorities. Sizes are rough: S is one pull request or a configuration
change, M is a handful of pull requests, L is a multi-step effort with a migration or an
experiment. "Needs Nano" refers to question numbers in [QUESTIONS.md](QUESTIONS.md).

Status: draft, with a status snapshot as of 2026-12-02 below. The plan still assumes the
recommendations in QUESTIONS.md that Nano has not answered. A different answer to L6 or R2
changes the shape of L3 or R3 (M1 and O2 are answered; see DECISIONS.md).

## Status as of 2026-12-02

Read from Mill Board (cards tagged `millwright` or `millwright:phase-N`, archived included,
plus the cards each milestone names), remind-me and rusty_mill PRs. Marks: **done**,
**open** (work under way, not finished), **blocked** (waits on a named person or thing),
**not started**. *Merged* means the PR is on `main`; *live* means it is deployed and
checked, and is only claimed where a card or memory says so. Of the 27 tagged cards, 24 are Done and 3 are open (#24, #1424 and #1671, this
refresh). On 2026-12-02 11 more cards were tagged and #1675 (P1) was created; see "Cards to review" below.

| Code | Status | Evidence | Merged or live |
| --- | --- | --- | --- |
| G0 | done | #1448 (Done 2026-11-25); PR #1639; AGENTS.md "New work: notes first" section | live (docs rule) |
| G1 | blocked | #24 (Backlog; G1 accepted 2026-11-30). Built: #1654 `record`, #1658 label, #1664 `agent_enrol`, #1667 `agent_register`, #1668 | built parts merged; the ruleset change (0 to 1 approval, ruleset 24802062) is Nano's and he will apply it when ready (2026-12-02); he says the Apps are built (not verified here); the AGENTS.md merge rule is unchanged |
| G2 | not started | No card, no digest found | none |
| G3 | not started | Waits on L2 and P2 | none |
| G4 | not started | Waits on L3 and G3 | none |
| B0 | done | #1447 (Done 2026-11-29); #1643 project status; Ledger, Conflux closed (#928, #847 by Nano); four projects set paused 2026-11-15 | live. #1447 applied 56 clear parks and then Proposals A and B; its unsure list and conditional closes were not applied. apprentice_ai went back to active on 2026-11-20 |
| B1 | done | #1434, #1435, #1436, #1437, #1439, #1568 (milestone 4 of 4 done); per-agent logins #1654, #1658, #1664, #1667 | #1434 deployed and verified 2026-11-30. #1435 to #1437 merged (#1910, #1914, #1918; 2026-11-26); their cards still read "not deployed" |
| B2 | done | #1438 (Done 2026-11-19); ADR-0007 merged as PR #1637 and now reads Accepted (2026-11-18, Nano: "I approve it", `mem_573093b1e0b143c1986f9da69f09c13e`); PR #1811 `SqliteStore` merged 2026-11-19 | merged. B3's migration, deletions and archive stay separately authorised |
| B3 | open | `SqliteStore` merged (PR #1811). Owner-reported 2026-12-02: the board has migrated to its own store and rusty_tick is retired. Not met: adapter removal. `tick` is still exported (`src/lib.rs`), `TickStore` is still imported (`src/main.rs`), and `tests/store_contract.rs` still exercises it. ADR-0007 also separates cutover from removal and archive after the rollback window | cutover live per Nano (migration record not checked); removal not done |
| B4 | not started | Waits on L3 and B3 | none |
| R0 | done | #1449 (Done 2026-11-25) | notes in remind-me |
| R1 | done | #1450, #1183 (Done 2026-11-16); rusty-remind-me #389 | live: core profile deployed on remindme 2026-11-15 |
| R2 | done | #1617 (Done 2026-11-23) | merged |
| R3 | open | #1618 (Done 2026-11-26): spec signed 2026-11-21, three candidates run, Nano chose SQLite on 2026-11-25. The OAuth review (R7, R8) has no card | store chosen, not adopted |
| R4 | not started | Needs Nano's authorisation to migrate. Related: #528 transcript store and #1616 protected dialog rows (#1616 Done 2026-11-23) | none |
| L0 | done | #1077, #1402; Let Em Loose D128 to D130 | live (docs) |
| L1 | done | #1092 (Done 2026-11-25), #1123, #1124, #1556 | live: BaileyAi host (D131); the run results below |
| L2 | done | #1166 (Done 2026-11-24); smoke-1 to smoke-3 on 2026-11-17, `bbp verify` chain intact; #1642 end-to-end run 2026-11-30 | live. Builder-run: no re-run by a reviewer from the other model family is recorded |
| L3 | open | Ready, tagged `m2`, and `millwright:phase-3` since 2026-12-02 (tagging does not pass a gate): #1234 done; #1236 done check met, waits on Nano to move; #1319 criteria met; #1238 golden set needs Nano; #1320 run and #1321 shadow run need hands on; #1322 judge | none |
| L4 | not started | Waits on L3 and G4 | none |
| P0 | done | portfolio_intelligence PR #18 (D38 to D44), 2026-11-12 | merged |
| P1 | not started | #1675 (Backlog, linked to milestone "Millwright P1: slim down"); no work yet | none |
| P2 | open | #1424 (V&V: "builder work complete; awaiting independent validation"); PRs #20, #34, #41, #50, #51, #52. Live smoke 2026-11-17 operator-run, one bug fixed (#51) | merged, not independently validated. #1425 was moved to Done on Nano's request 2026-11-17 without independent acceptance |
| P3 | not started | The smoke ran extract on four READMEs; overlap was not exercised | none |
| P4 | not started | Waits on P3 and B3 | none |
| S0 | done | #1449; b0-triage-approved; #928 and #847 closed by Nano | closed |
| S1 | done | PR #1679; baileyrd/ledger#5 merged (pin 1.98.1, rusqlite 0.41.1); Conflux repo archived | merged |
| S2 | not started | No cards. Communications cards were parked on 2026-11-29 (#1447 Proposal A) | none |
| S3 | not started | Waits on S2 | none |
| S4 | not started | Waits on S3 | none |

Totals: 13 done, 5 open or blocked (G1, B3, R3, L3, P2), 12 not started. Before 2026-12-02 phases 2 to 4 had no tagged cards; the cards tagged that day are listed under "Cards to review". For G2 to G4, B4, R4, L4,
P1, P3, P4 and S2 to S4 no work was found, so it is not started rather than unlabelled. Work
that ran ahead of its gate: R2, R3, B2 and the L3 cards.

### Decision status marks (2026-12-02)

Where a decision in [DECISIONS.md](DECISIONS.md) has been carried out, or its premise has moved.
No decision changes here; milestone evidence is in the table above. Moved unedited from
DECISIONS.md when it became generated (D1236); lel-freeze is since superseded by
lel-freeze-lifted.

| Key | Mark |
| --- | --- |
| name | Reviewed 2026-12-02: Nano kept it as is |
| M-merge | Still not in effect: G1 accepted 2026-11-30; Apps built per Nano, ruleset not yet applied (#24) |
| m1-role-fix, m2-design-role | Built as `record` (#1654), labels (#1658), `agent_enrol` (#1664), `agent_register` (#1667); the AGENTS.md merge rule is unchanged |
| o2-claude-github-app | Accepted with g1-identity.md options a and b on 2026-11-30; Apps built per Nano 2026-12-02 |
| b0-triage-approved, close-ledger, pause-conflux, archive-swarm-os | Carried out (S0, S1 done; #928 and #847 closed by Nano) |
| paused-project-status, project-status-order | Carried out (PR #1643). apprentice_ai was set back to active on 2026-11-20 |
| project-priorities | In force; open cards in paused and archived projects were parked on 2026-11-29 (#1447) |
| board-store-design-start | B2 done: ADR-0007 merged (PR #1637) and Accepted 2026-11-18 (`mem_573093b1e0b143c1986f9da69f09c13e`); `SqliteStore` merged (PR #1811). B3 cutover reported by Nano 2026-12-02 (b3-board-migrated); B3 stays open until the Tick adapter is removed |
| remind-me-order | Seams and port done (#1617); benchmark run, SQLite chosen 2026-11-25 (remind-me-store-sqlite); R4 migration not authorised |
| l2-baileyai-host, lel-m1-commit | Carried out: deploy and smoke runs done 2026-11-17 to 2026-11-24 |
| lel-freeze | Smoke runs done; the dedup cards (#1234 to #1322) are Ready |
| triage-close-won't-do | Carried out for Ledger and Conflux; the board refuses to close started cards (handoff Q11) |

### Phase gates now

| Gate | Passable now? | Why |
| --- | --- | --- |
| 0 to 1 | Passed; Nano confirmed 2026-12-02 | Ledger and Conflux hold no open cards; every project has a priority (#1448); the entry rule is in AGENTS.md; the paused status exists and is set. The gate text names four paused projects, and apprentice_ai is active again since 2026-11-20 |
| 1 to 2 | No | G1 is open: the ruleset is not applied (the Apps are built, per Nano), so there is no demonstration of a builder refused at a gate and a self-merge, and no routine PR has merged on green CI plus a cross-family review with no action from Nano. The default-search part is met (R1) |
| 2 to 3 | No | The smoke run and the live sync both happened, but both were run by builders and neither was re-run by a reviewer from the other model family. It also sits behind 1 to 2 |
| 3 to 4 | No | Not started |

### Cards to review

Listed, not decided. Nano says which to tag, create or leave.

- **Milestones with no card:** G2, G3, G4, B4, R4, L4, P3, P4, S2, S3, S4 and the R3 OAuth review (R7, R8). P1 got #1675 on 2026-12-02 (Nano's go); R4 has only #528 as related work.
- **Tagged 2026-12-02** with `millwright`, a phase tag and the milestone code: #1556 (L1, phase-1); #1166 (L2, phase-2); #1438 (B2 and B3, phase-2, the earlier of the two); #1234, #1236, #1238 and #1319 to #1322 (L3, phase-3); #528 (R4, phase-4). The board dropped #1438's `needs-nano` tag on save. The G1 PRs (#1654, #1658, #1664, #1667) name no card; which card each closes was not checked.
- **Phase tag that disagrees with the table:** #1424 and #1425 carry `millwright:phase-0` but are P2's work, a Phase 2 milestone.
- **Card state that disagrees with a decision or memory:** #1564 says "waiting on Nano's deploy and dry run", while remind-me records `decisions normalize --apply` as run live on 2026-11-20 (`mem_0f2a0c7772e94c1cbb3b1e885c162ef8`).

## Overview

| Workstream | Phase 0 | Phase 1 | Phase 2 | Phase 3 | Phase 4 |
| --- | --- | --- | --- | --- | --- |
| Governance | G0 Priorities | **G1 Identities** | G2 Coordinator | G3 Review | G4 Evidence gates |
| Mill Board | **B0 Triage** | B1 Lean cards | B2 Store design | B3 Migration | B4 Claims view |
| remind-me | R0 Notes | R1 Dormancy fix | R2 Storage port | R3 Benchmark | R4 Refinement |
| Let Em Loose | L0 Commit | L1 Deploy | **L2 Smoke run** | **L3 Experiment** | **L4 Real intent** |
| Portfolio Intelligence | P0 MVP path | P1 Slim down | **P2 Live path** | **P3 Overlaps** | P4 Agent access |
| Side projects | S0 Close out | S1 Hygiene | S2 Trials | S3 Jujutsu | S4 Converge |

Bold marks the critical path. remind-me and Portfolio Intelligence work happens in their
own repositories; everything else is in `rusty_mill`.

## Critical path

B0, then G1, then L2 and P2 together, then L3 and P3 together, then L4. Everything else
has slack and can slip a phase without delaying the end state.

- Phase 0 and G1 are small, and every later milestone lands through the merge flow G1 creates.
- B0 ends with Mill Board's paused project status, its next change after G1's change in flight and ahead of the rest of B1 and the ADR-0007 store PR #1438 (DECISIONS.md project-status-order, which overrides board-improvements-order for this item). The 0-to-1 gate passes after G1 has started; G1 does not wait for it.
- L3 is the longest single item and the only one that needs sustained time from Nano
  (golden set, shadow run, judging). Protect it from new design work.

## Phase gates

| Gate | Passes when | Who checks |
| --- | --- | --- |
| 0 to 1 | Ledger and Conflux have no open cards and the paused projects carry Mill Board's paused project status; every remaining project has a priority from Nano; the entry rule is written into AGENTS.md | Duetius reports; Nano confirms |
| 1 to 2 | A builder agent is refused at a gate and at a self-merge; one routine PR merges on green CI plus a cross-family review with no action from Nano; an untouched decision appears in default search | Dottius demonstrates on a test PR |
| 2 to 3 | The smoke run completes with a replayable log; Portfolio Intelligence lists the real repositories from a live sync | A reviewer from the other model family re-runs both |
| 3 to 4 | The overlap report names the overlaps the 2026-11-10 audits found; the experiment has a written verdict against rusty_fclone; the storage benchmark has a winner; the board runs on its own store | Nano on the experiment verdict; agents on the rest |

## Governance

| Code | Deliverable | Done when | Depends on | Lane | Size | Needs Nano |
| --- | --- | --- | --- | --- | --- | --- |
| G0 | Project priorities and the entry rule | Every active project has a priority; "notes first, cards on commitment" is in AGENTS.md | B0 | Nano, Design | S | M4, E1, E3 |
| G1 | Agent identities, least-privilege roles, cross-family review, and the machine-verified evidence checks M-merge requires; only then does the new merge rule take effect | The Phase 1 gate demonstration passes on rusty_mill and remind-me | G0 | Build, Merge steward | M | M1, M2, M5, O1 to O4 |
| G2 | Coordinator lane and a metrics baseline | Duetius posts a daily digest; the four numbers are recorded for the first time | G1 | Coordination | S | O3 |
| G3 | Review of the stopgap | A written comparison of review-gated merges against what the first runs showed, with changes proposed | L2, P2 | Coordination, Research | S | Read and react |
| G4 | Evidence gates take over | Work routed through Let Em Loose merges on its evidence; review-based gating stays for everything else | L3, G3 | Build, Merge steward | M | Inbox only |

## Mill Board

| Code | Deliverable | Done when | Depends on | Lane | Size | Needs Nano |
| --- | --- | --- | --- | --- | --- | --- |
| B0 | Backlog triage | Ledger and Conflux hold no open cards; the paused projects (rocket_league, apprentice_ai, mediboard, rusty_meshed) carry Mill Board's paused project status, with their cards left open under it; each remaining project's proposal is approved and applied | X answers; the paused project status on Mill Board (after G1's change, ahead of #1438; project-status-order) | Coordination, Design | M | E2, X1 to X3, approve each list, approve the paused-status design (X4 to X6 feed S2, S3, B3) |
| B1 | Lean cards and per-agent logins | Agents list summaries by default; each agent signs in as itself; adding a card can set priority and links in one call | G1 | Build | M | M1, M2 |
| B2 | Own-store design | A design note for the SQLite store, migration and rollback is approved | B0 | Build, Review | S | Approve the design (M3 answered 2026-11-12) |
| B3 | Migration to the board's own store | Dry run shows no difference; production migration done; the rusty_tick and engine adapters are removed; rusty_tick archived | B2 | Build, Merge steward | L | Authorise the migration and the deletions |
| B4 | Claims view | The board shows Let Em Loose claims and the inbox as its main agent-facing surface; columns stay for work that does not run through it | L3, B3 | Build | M | Inbox only |

## remind-me

| Code | Deliverable | Done when | Depends on | Lane | Size | Needs Nano |
| --- | --- | --- | --- | --- | --- | --- |
| R0 | Notes and conclusions stored | Each experiment has a one-page conclusion and each folded project a design note, searchable by project | B0 | Design, Coordination | S | X1 to X3 |
| R1 | Dormancy fix | Decisions and preferences never drop out of default search by age; a test proves it; the deployed tool profile is confirmed | None | Build | S | R1, R9 |
| R2 | Storage port and a test set | The mirrored storage layers are one interface; a 50-query golden set with expected results runs in CI | R1 | Build, Research | M | R2 |
| R3 | Benchmark and store decision; OAuth review | The current engine, SQLite and Ledger's store are measured on real data; a winner is chosen; the OAuth review has a findings list | R2 | Build, Review | M | R3, R7, R8, choose the store |
| R4 | Background refinement and intake | Store migrated if the winner changed; refinement runs as a background worker; pipeline tools leave the agent-facing surface; knowledge intake resumes | R3, L3 | Build | L | R4 to R6, authorise the migration |

## Let Em Loose

| Code | Deliverable | Done when | Depends on | Lane | Size | Needs Nano |
| --- | --- | --- | --- | --- | --- | --- |
| L0 | First milestone committed | #758 (items 1-3), #1123, #1124 and #1166 are in Ready, with #1092 following (L2 confirmed BaileyAi as host); their designs are batch-approved; the design freeze is recorded | None | Nano, Design | S | None left (decided: lel-m1-commit, lel-lost-designs, lel-m1-design-batch, lel-freeze, l2-baileyai-host) |
| L1 | Deployment and prompts | The protocol host, orch and the inbox run on BaileyAi; the four lens prompts and the cost breaker wiring are merged | L0, G1 | Build | M | L4 |
| L2 | Smoke run | One toy claim settles on the local model with a log that replays to the same outcome | L1 | Build, Review | S | L3 |
| L3 | Duplicate-file experiment, stage one | Built from intent alone using the Codex container; golden set signed; shadow run done; a verdict against rusty_fclone on the five success criteria | L2 | Build, Research, Nano | L | L5, L6, L10, sign the golden set, judge the result |
| L4 | First real intent | One real change to the ecosystem is built through it and merged on its evidence; jailed terminals and value scheduling re-enter scope | L3, G4 | All lanes | L | Intent and inbox only |

Let Em Loose questions go to `let-em-loose-expert`, not to this folder.

## Portfolio Intelligence

| Code | Deliverable | Done when | Depends on | Lane | Size | Needs Nano |
| --- | --- | --- | --- | --- | --- | --- |
| P0 | Scope decided | The shorter MVP path is approved or changed; the 14 defaulted decisions are each kept, changed or waved through | None | Nano | S | P1, P3 |
| P1 | Slim down | A five-line threat model replaces the revocation criteria; one short status file replaces the ledger; the stale workflow file is retired | P0, G1 | Build | S | P4, P6 |
| P2 | Live path | One PR adds a GitHub transport, a sync command and a repository query; the output lists the real repositories | P1 | Build, Review | M | P2 |
| P3 | Overlap report into remind-me | An extractor reads Cargo manifests and README headings at pinned commits; the report flags the overlaps the audits found; findings post into remind-me; the registry becomes the authority for project identity | P2, R0 | Build, Research | L | P5, P7, P8 |
| P4 | Agent access and prioritisation | Agents can query it directly; the board checks it when a card is added; Cargo impact analysis and scoring follow, ranked by use | P3, B3 | Build | L | P9 |

## Side projects

| Code | Deliverable | Done when | Depends on | Lane | Size | Needs Nano |
| --- | --- | --- | --- | --- | --- | --- |
| S0 | Experiments closed out | Ledger, Conflux and Swarm OS each have a conclusion in remind-me and no open cards; Swarm OS is labelled a prototype | B0 | Design, Coordination | S | X1 to X3 |
| S1 | Shared hygiene | Ledger pinned to rusty_mill's 1.98.1 and on rusqlite 0.41; Conflux's repo archived. Converge and Communications are left alone (s1-hygiene-scope). Done 2026-11-13: baileyrd/ledger#5 merged (pin 1.98.1, rusqlite 0.41.1), Conflux archived | S0 | Build | S | E4 |
| S2 | Two bounded trials | Communications has run one real-model trial and has a one-page conclusion; Converge has baseline numbers for rework, integration latency and redundant builds | G1 | Research, Build | M | X4, X5, a call budget |
| S3 | Jujutsu trial | Two weeks of real work with Jujutsu, the merge queue and the affected-crate planner, measured against the baseline | S2 | Build, Merge steward | M | None |
| S4 | Converge decision | A go or no-go on the kernel, written from the measured numbers | S3 | Nano | S | Decide |

## Putting this on the board

The board holds committed work only, so the roadmap does not become 30 cards.

1. One milestone per phase in each affected project, undated until Nano sets priorities.
2. Card only Phase 0 and Phase 1 now. Existing cards that already cover a milestone are linked, not duplicated.
3. A later phase's cards are written when the gate before it passes, using the previous phase's retro.
4. Cards made obsolete by this roadmap are marked superseded during the Phase 0 triage.
5. Use a `millwright` tag and phase tags. Do not create a Millwright project.

## Cadence

- Daily: Duetius's digest of what merged, what is blocked and what waits on Nano.
- At each gate: the demonstration in the gates table, then a short retro saved to remind-me.
- After Phase 2: dates are added to Phases 3 and 4.

## Not on this roadmap

New repositories, new Let Em Loose design, the remind-me UI overhaul and graph view, the
Mill Board live flow view, value scheduling, the alien lens, the Hermes Kanban pilot and
the Converge kernel. Each can return at Phase 4, ranked by evidence from the runs.

## Assumptions to check

- Sizes are estimates from reading the repositories and decision records, not measured velocities.
- The BBP and orch code was not read in depth and their tests were not run when this was
  written; L1 and L2 are where that gets checked.
