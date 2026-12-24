# Millwright

Millwright is the programme that came out of the 2026-11-10 ecosystem audits: improve
the tools the rest of Rusty Mill runs on, then use them. It is a label for a programme
(Nano, 2026-11-11). It is not a crate, a repository or a Mill Board project.

Status: **under way; unanswered questions are still recommendations only.** Settled
answers are in [DECISIONS.md](DECISIONS.md); open ones stay in [QUESTIONS.md](QUESTIONS.md).

## Where we are (2026-12-02)

- Phase 0 is done and the 0-to-1 gate passed (Nano confirmed 2026-12-02; the gate text
  counts four paused projects, and apprentice_ai is active again).
- Phase 1 is open. R1 and B1 are done; **G1 is the blocker**. Nano accepted it on
  2026-11-30; he says the Apps are built and the ruleset waits until he is ready (card #24). The
  1-to-2 gate is not passable.
- Phase 2 and 3 work has run ahead of its gate, and Nano says let it run: the Let Em Loose smoke runs (L2 done),
  the remind-me store benchmark (R3, SQLite chosen) and the Portfolio Intelligence live
  smoke (P2, awaiting independent validation, card #1424).
- Of 30 milestones: 13 done, 5 open or blocked, 12 not started. Per-milestone evidence is
  in [ROADMAP.md](ROADMAP.md#status-as-of-2026-12-02).
- Merged is not live: #1435 to #1437 are merged and their cards read "not deployed"; #1564
  waits on a deploy and a dry run.
- The decision that named the programme (DECISIONS.md `name`, 2026-11-11) was reviewed
  2026-12-02: Nano kept the name as is.

## Questions for Nano

Raised by the 2026-12-02 status refresh (card #1671). Nothing below is decided.

1. ~~**Programme name:**~~ Answered 2026-12-02: keep "Millwright" as it is (Nano, project thread, message `cmsg_01632CBKCXsWe6RyFWvE9dovQqobNLGKDf28RNDZsiL4eF`).
2. ~~**0-to-1 gate:**~~ Answered 2026-12-02: Nano believes it passed and confirms it (same message). The gate text can drop "four paused projects"; apprentice_ai is active again.
3. ~~**G1 (#24):**~~ Answered 2026-12-02: the GitHub Apps are built; the ruleset will be applied when Nano is ready (messages `cmsg_01632CBKCXsWe6RyFWvE9dovQqobNLGKDf28RNDZsiL4eF`, `cmsg_01632CBKCXsWe6RyFWvE9dovQefyGFAcWFNevHv7L2ja3u`). Not yet applied and not verified here, so 1-to-2 stays closed.
4. ~~**Order of phases:**~~ Answered 2026-12-02: "Let em run" (phases 2 and 3 work may run ahead of the gates; message `cmsg_01632CBKCXsWe6RyFWvE9dov8o5TEHq3TAMzeYoaf7x6kg`).
5. ~~**B3:**~~ Answered 2026-12-02: the board has migrated to its own store and rusty_tick is retired. Owner-reported cutover. B3 stays open: the Tick adapter is still in the code and ADR-0007 separates removal and archive from cutover.
6. **Deployed or not:** Nano is not sure. Are #1435 to #1437 live (the #1434 deploy on 2026-11-30 may have carried them), and has #1564's deploy and dry run happened? Needs a check on the host.
7. **R3 follow-through:** Nano asked what R4 is. R4 is remind-me's background refinement and intake (ROADMAP.md): migrate the store to SQLite, run refinement as a background worker, move pipeline tools off the agent surface and resume knowledge intake. Open: authorise R4's migration, and give the OAuth review (R7, R8) a card?
8. ~~**P2 and #1425:**~~ Answered 2026-12-02: yes, schedule independent validation of #1424.
9. ~~**Missing cards:**~~ Answered 2026-12-02: yes, tag the untagged cards under "Cards to review" in ROADMAP.md and card P1. Done 2026-12-02: 11 cards tagged, P1 carded as #1675.
10. **S2:** Nano is not sure. Communications cards were parked on 2026-11-29; does "one trial, then close" still stand?
11. ~~**Pending docs bundle:**~~ Answered 2026-12-02: drop it.
12. ~~**New decisions not recorded here:**~~ Answered 2026-12-02: yes; added to DECISIONS.md.

## Not decided

Everything open in [QUESTIONS.md](QUESTIONS.md). The ask-first list (migrations, deletions, dependency and
toolchain bumps, public API changes) stands under M-merge (m5-ask-first-stands).

Decisions logged under other projects: D1183 (rusty_fuse).

## The plan in five phases

Each phase improves a tool that the next phase depends on. A phase is finished when
its exit test passes, not when its cards close.

| Phase | Improves | Uses | Exit test |
| --- | --- | --- | --- |
| 0. Clear the ground | The board and its backlog | The audits and the questions | Ledger and Conflux hold no open cards; paused projects carry the board's paused status; every remaining project has a priority from Nano; the entry rule is in AGENTS.md |
| 1. Make the controls real | Identities, roles, review rules; remind-me dormancy | A lean board with priorities | An agent is refused at a gate and at a self-merge; a routine PR merges on green CI plus a cross-family review with no action from Nano |
| 2. First real runs | Let Em Loose and Portfolio Intelligence | Enforced review and automatic merge | A smoke run settles one toy claim; a live sync lists the real repositories |
| 3. Turn the tools on the ecosystem | Storage under remind-me and Mill Board | The two engines that now run | The overlap report names what the audits found by hand; the duplicate-file experiment is judged; the benchmark has a winner |
| 4. Let the tools build the tools | Whatever the evidence ranks next | The whole stack | One real change ships from intent and the inbox alone |

## Rules of engagement

- **Exit test before the next phase.**
- **One change in flight per system.** Systems move in parallel with each other.
- **Run before you design more.** No new design on a system that has not run end to end.
- **Checked, not claimed.** Done means a test, a run or a merged commit another agent can verify.
- **A retro at each gate**, saved to remind-me, with four numbers: decisions asked of Nano
  per week, cards flowed versus logged after the fact, open backlog cards, and time from
  intent to merge.
- **Ask-first still applies:** migrations, deletions, dependency and toolchain bumps,
  public API changes.
- **AGENTS.md is in force as written.** The merge rule changes only once machine-verified
  evidence checks and per-agent credentials exist (DECISIONS.md, M-merge). G1 builds them.

## What waits until Phase 3 passes

New repositories, new Let Em Loose design, the knowledge pipeline, the Converge kernel,
the remind-me UI overhaul and graph view, the Mill Board live flow view.

## Where the work lives

Mill Board, Let Em Loose (BBP, orch) and the shared crates are in `rusty_mill`. remind-me
(`rusty-remind-me`) and Portfolio Intelligence (`portfolio-intelligence`, with its own
`portfolio-intelligence-expert`) live in their own repositories.

## Files

- [ROADMAP.md](ROADMAP.md): 30 milestones, phase gates, critical path.
- [QUESTIONS.md](QUESTIONS.md): every open Millwright question, with recommendations; generated from remind-me (D1234).
- [DECISIONS.md](DECISIONS.md): what Nano has decided, with date and reason; generated from remind-me.
- [QUESTIONS-legacy.md](QUESTIONS-legacy.md): answered questions from before the switch, frozen.
- [PRIORITIES.md](PRIORITIES.md): each board project's priority tier; agents pull work from it.
- [g1-identity.md](g1-identity.md): G1 report on Claude's GitHub identity and cross-family review (card #24).
- [architecture.svg](architecture.svg): agents, shared systems, and what is off the main path.
- [handoff/](handoff/SPEC.md): the pack behind `millwright-expert`, which answers programme
  questions (phase, gate, sequencing, which milestone, what waits) before Nano is asked.

## Sources

The audits and working drafts live outside the repo: remind-me audit, Mill Board audit,
Portfolio Intelligence audit, the five-repo ecosystem audit and the Assistant Operating
Model. Their links are in remind-me under the tags `audit` (2026-11-10) and `millwright`.
