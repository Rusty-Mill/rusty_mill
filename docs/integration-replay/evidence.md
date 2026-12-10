# Evidence and assessment, 2026-12-09

Home: `docs/integration-replay/evidence.md` on `main` after integration. Replay/report version 4; public fact format version 1.
All times below are UTC and windows are half-open.

| Metric / denominator | Baseline [Dec 7 18:56:26, Dec 8 18:56:26) | Pilot [Dec 8 18:56:26, Dec 9 18:56:26) |
| --- | ---: | ---: |
| Open at start | 25 | 9 |
| New PRs | 42 | 23 |
| Merged PRs | 58 | 23 |
| Closed without merge | 0 | 1 |
| Open at end | 9 | 8 |
| Observed enqueue events / pre-enqueue decisions | 56 | 23 |
| Observed merge outcomes / queued-finality decisions | 58 | 23 |
| Observed queue removals | 65 | 24 |
| Enqueue + merge observations evaluated | 114 | 46 |
| Provenance-complete admission observations | 0 / 114 | 0 / 46 |
| Simulated admitted observations | 0 / 114 | 0 / 46 |
| Missing-provenance discrepancies | 114 | 46 |
| Established policy differences / observed defects | 0 / 0 | 0 / 0 |

Inventory checks reproduce `25 + 42 - 58 = 9` and `9 + 23 - 23 - 1 = 8`.
An enqueue is an event; a merge is a PR outcome. The admission-observation
counts deliberately retain both, including repeated enqueues. They are not
unique PR counts or throughput estimates. Carry-in queue entries explain why
merges need not equal enqueues within a window. Queue removals include merges,
so a removal is not automatically a failure.

Every observed enqueue/merge discrepancy is in
[baseline-discrepancies.csv](results/baseline-discrepancies.csv) and
[pilot-discrepancies.csv](results/pilot-discrepancies.csv), with PR, timestamp,
operation, source, classification and all reasons. All normalized lifecycle rows
are in both `*-input.json` files; all evaluator results are in `*-output.json`.
The outputs cover the entire specified clock ranges over accessible facts but
**are incomplete policy replays**: permission provenance coverage is 0/160.
Zero historical simulated admissions demonstrates fail-closed unknown handling;
it does not validate a useful live admission rate. Synthetic controls separately
prove that complete allowed evidence can admit. No overall throughput or
controller-effort gain is proven; 58 versus 23 merges alone cannot establish one.

Public facts were reconstructed with authorized read-only GitHub REST calls.
`public-evidence.json` contains only PR number, lifecycle timestamps, queue events,
null observed timeline heads, endpoint attribution and the two collision run
identities. No PR titles, bodies, comments, private quotations or credentials
are included. The five search responses all reported `incomplete_results=false`
and every response fit its 100-row page: created 65, merged 81, closed 82,
pre-existing closed-after-start 23, pre-existing still-open 2. Their union is
90 PRs. All pages of each of those 90 PRs' timelines were read, selecting only
lifecycle event type/time/head; 379 selected rows include context outside the
windows. The committed input preserves this context without evaluating it as
window admissions. Later activity beyond the upper bound is excluded.

Collection endpoint/query record (collection is separate from offline replay):

- `GET /search/issues`, `repo:Rusty-Mill/rusty_mill is:pr merged:2026-12-07T18:56:26Z..2026-12-09T18:56:25Z`, `per_page=100`.
- Same endpoint with `created:` and `closed:` replacing `merged:`.
- Same endpoint with `created:<2026-12-07T18:56:26Z closed:>=2026-12-07T18:56:26Z`.
- Same endpoint with `is:open created:<2026-12-07T18:56:26Z`.
- `GET /repos/Rusty-Mill/rusty_mill/issues/{pr}/timeline?per_page=100`, all pages.
- `GET /repos/Rusty-Mill/rusty_mill/actions/runs/{id}` for the two collision IDs;
  `GET /repos/Rusty-Mill/rusty_mill/git/commits/{group_sha}` for ordered parents.

Queries used GitHub's inclusive end-second syntax; normalization enforces the
specified exclusive upper boundary again. Lifecycle inventory uses PR records'
merged/closed timestamps rather than counting timeline `closed` events. The
baseline timeline has 59 `closed` events for 58 merged PRs because #2205 has
both 19:32:37 and 19:32:38 close observations. Neither observation is discarded
from public-evidence.json; this is a source/event-count discrepancy, not another
closed PR. Other timeline close timestamps can trail merge time by a second.
No reopened events were observed in either window. Historical inventories assume
accessible API lifecycle records reflect those transitions; deleted records,
retention, search omissions and inaccessible evidence remain unknown.

Private input result: the owner-nominated measurement ZIP and assessment resolved
through authorized Library preparation, but both downloads returned proxy tunnel
HTTP 403. No private source bytes were installed or committed. The historical
owner-decision ledger and private assessment could not be compared locally.
The committed public-only dataset contains no owner-decision evidence; absence
is not a denial. Later local supplements remain separate from this public dataset.
Synthetic authorization fixtures are explicitly invented assertions.
There is no inferred permission. Review/authorization/holds/dependency state at
historical admissions and full check/group provenance were not reconstructed;
all are explicit unknowns. Historical enqueues and merges supply no ground truth
for permission and do not turn these unknowns into approvals.

The #2255 immutable-identity regression uses independently fetched public facts:

| Run | Attempt | Group SHA | Reviewed PR parent | Outcome |
| --- | ---: | --- | --- | --- |
| 48163024315 | 1 | `82c8b57e17aaf8054849e6d70cf7ae8ce22d918c` | `9cdd67693dcbe3d583c1fc4d6127e5dae829bf7f` | failure |
| 48170544524 | 1 | `d99efe00515960a5cbf914ffb517e94661187b4d` | `fadc9b6906bac2252f49521e61b857cd6951d94f` | success |

Both have base `87075bd00c32d83cf101fbfbfa0605e0114fb201`, the same mutable
queue ref `gh-readonly-queue/main/pr-2255-87075bd00c32d83cf101fbfbfa0605e0114fb201`,
and workflow `ci.yml` / `merge_group`. Their timeline enqueues at 21:14:44 and
21:54:43 have null `head_sha`. They cannot be bound to immutable group identity
from that null field or ref alone. The collision fixture uses these immutable
identities with **synthetic** review/permission evidence; its delayed failure and
removal order is an adversarial simulation, not a claim about actual delivery.
The failed old group cannot remove the new operation or consume a new attempt.

Stage correction (consolidated review comment 7570121321): every enqueue row is
now evaluated as `pre_enqueue`, requiring independently verified source-head
review/authorization/dependencies/holds and required PR CI, without group CI.
Every merge row is evaluated as `queued_finality`, adding exact immutable group
provenance, an attributable original-intent receipt and green protected group CI.
The original PR-tested base and protected first parent are separate; an advanced
parent needs explicit authority. The public-only records lack the original-intent
receipt, which is now an additional explicit finality gap, not invented evidence. CSV rows and coverage totals retain
these separate stages. Baseline remains 56 + 58 missing-provenance observations,
pilot 23 + 23; no observed enqueue is rejected for a future group gate. Remaining
source-head/common-gate provenance is still insufficient, so admissions stay zero.
Private supplemental observations can improve observation coverage without filling
those missing scopes; their actual per-row delta stays local. Public CI requires
none of the private inputs. Card #1784 is the owner-verified tracking pointer.

Local verification of the corrected implementation:

- 41 focused unittest cases, including 69 negative JSON events, one additional
  invalid-parent negative, pre-enqueue and queued-finality positives, 20 process
  crash points, run-ID reuse across event/head identities, durable run binding,
  untrusted-denial classification, unequal CI/group bases with verified original
  intent and explicit advance authority; embedded-only binding persistence at the
  original decision time, restart conflicts, atomic before/after crash, historical
  embedded contradictions and rejection of unverified claims; exact window reproduction.
  Zero false fixture admissions.
- `changes.py check`, Python compileall, hash verification and `git diff --check`.
- Local broad suite cannot fully pass because `cargo` is absent (six unrelated
  Cargo-dependent test errors; full invocation recorded in the handoff). No Rust
  source/package or workflow changes are included. Previous PR heads passed normal
  CI; the corrected exact head must independently pass its normal required CI.
- GitHub owns current check/review state; links and exact SHA in the handoff are
  the authority, not copied status here.

Recommendation for Phase 2: keep it unstarted. First obtain authorized,
sanitized head-scoped owner-decision evidence and independently review current-head identity,
issuer/reviewer attribution and the missing historical check/group evidence.
Then rerun this entry point, resolve or explicitly accept every remaining gap,
and independently review the proposed live port's idempotency and reconciliation
contract. A separate owner decision would need to authorize any live adapter,
permission change, webhook, rollout or deployment. This PR provides no such
permission. CI scheduling latency is a separate investigation and not a
prerequisite or deliverable here.

The CI provenance correction for review thread 4865889434 changes no public
historical verdict, reason or denominator. The window outputs differ only in
replay version and canonical input hashes. Schema 4 rejects old databases whose
cached events may have relied on original-intent checks without persisting them.
The optional real local observation replay remains ineligible; no owner state or
permission is manufactured by this correction.
