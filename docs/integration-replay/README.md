# Offline integration replay, Phase 1

Home: `docs/integration-replay/README.md` on `main` after integration. This slice
is a deterministic simulation with local files and a disposable SQLite database.
It contains no forge client, network writes, credentials, scheduler, webhook,
queue adapter or deployment. Existing queue automation and safeguards are untouched.
Phase 2 needs a separate owner decision; this PR does not authorize it.

Implementation starts from `main` c9b373b5de6420ef9c674ed06b41a832ff59aaa7,
read alongside AGENTS.md, CONTRIBUTING.md, ADR-0009, the Millwright programme's
README/PRIORITIES/DECISIONS, CI planner/workflow, reaper and the sources below.
Rusty Mill is Normal priority; the owner's explicit assignment commits this slice.
Tracking is Mill Board card #1784, verified by the owner and linked to PR #2281.
The board owns its current column and claim. No duplicate card or identity change
is part of this implementation.

Run from the repository root with Python 3.10+ (standard library only):

```sh
python3 -m unittest discover -s .github/scripts -p 'test_integration_replay*.py' -v
python3 -m unittest discover -s .github/scripts -p 'test_*.py' -v
python3 .github/scripts/changes.py check
python3 -m compileall -q .github/scripts/integration_replay.py .github/scripts/integration_replay_report.py .github/scripts/test_integration_replay.py
scratch=$(mktemp -d)
python3 .github/scripts/integration_replay.py docs/integration-replay/pre-enqueue-replay.json --db "$scratch/pre-enqueue.db" > "$scratch/pre-enqueue-output.json"
python3 .github/scripts/integration_replay.py docs/integration-replay/synthetic-replay.json --db "$scratch/synthetic.db" > "$scratch/synthetic-output.json"
python3 .github/scripts/integration_replay.py docs/integration-replay/unequal-bases-replay.json --db "$scratch/stacked.db" > "$scratch/stacked-output.json"
python3 .github/scripts/integration_replay.py docs/integration-replay/collision-replay.json --db "$scratch/collision.db" > "$scratch/collision-output.json"
python3 .github/scripts/integration_replay_report.py docs/integration-replay/public-evidence.json "$scratch/results"
diff -r docs/integration-replay/results "$scratch/results"
python3 .github/scripts/integration_replay.py docs/integration-replay/results/baseline-input.json --db "$scratch/baseline.db" > "$scratch/baseline-cli.json"
python3 .github/scripts/integration_replay.py docs/integration-replay/results/pilot-input.json --db "$scratch/pilot.db" > "$scratch/pilot-cli.json"
sha256sum -c docs/integration-replay/SHA256SUMS
```

`--db` must name a disposable database. A non-replay database is refused. Input
version is 4. Schema 1/2/3 inputs/databases are refused; use the updated fixtures
and a fresh disposable database. Normalized public facts and local observation
file formats remain version 1. `now` is an explicit integer UTC epoch; no wall clock is read.
A database is bound to one version, policy and fixed time. Use a fresh database
for a different time/policy. The same replay against a restarted database returns
the same results. Event IDs and snapshot revisions are supplied by the input
normalizer, not guessed from arrival order. Snapshots are complete replacements;
unknown facts are `null`, never a default approval. Missing or extra fields are
rejected. Malformed events reject their transaction; earlier committed events
remain durable. Historical rows are validated before event processing.

The typed domain is `Identity`, `Evidence`, `Attestation`, `Check`, `Dependency`,
`Snapshot`, `IntentLink`, `Policy` and `Decision` in `integration_replay.py`. `evaluate` is the
single pure eligibility implementation. The ledger and historical report both
call it. Reasons are stable explicit strings. The JSON boundary, evaluator,
SQLite adapter and CLI have separate functions; there is no universal framework.
Python fits the existing standard-library CI tools and avoids package changes.

The admission policy requires an open, non-draft, conflict-free PR, a current
attributable review from a configured reviewer independent of author/controller,
current explicit authorization from a locally configured trusted issuer, exact
merged dependency heads and explicit empty holds/blockers. Every fact carries
origin, source, observation/expiry and immutable scope. One canonical evaluator
applies the common gates and explicit stage gates:

| Stage | Identity and required CI | Historical observations |
| --- | --- | --- |
| `pre_enqueue` | Exact repository/PR/reviewed source head/base; group is empty and parents are empty. Requires independently green required `pull_request` CI. It neither waits for group creation nor accepts group evidence in place of PR CI. | Enqueue is evaluated at its enqueue time. |
| `queued_finality` | Exact immutable group SHA and ordered parents `[group_base, reviewed PR head]`, distinct from source/base SHAs; independently green PR and protected `merge_group` CI. Common review/authorization/dependency/hold gates are rechecked for that scope. | Merge is verified at its merge time. |

PR checks retain `base`; merge-group checks use `group_base`. Unequal bases are
allowed only with a verified original-intent link and explicit base-advance
authority. The synthetic [unequal-bases fixture](unequal-bases-replay.json)
exercises this ordinary stacked-queue case, without claiming historical owner
permission. Missing/mismatched links, original holds/revocations, untrusted or
missing advance permission, and replacing either check base with the other fail.

Every required check must have correct repository, workflow path
(`.github/workflows/ci.yml`), check (`required-gate`), app, event, head, its appropriate base, run
ID and attempt. No post-enqueue evidence becomes pre-enqueue eligibility. A run
ID cannot be reused across incompatible event/head/repository/workflow/base/app
bindings, even under a different attempt. Attribution of failed checks also pins
run identity. One canonical `verified_checks` path supplies the evaluator, ledger persistence
and historical contradiction collection. Direct checks use the snapshot time.
Embedded checks contribute only through a bound, attributable original receipt
whose original intent passes the canonical evaluator at its own decision time.
Their original time and scope are used even if that evidence has expired by
finality; they are not refreshed to the finality time. Unverified receipts or
checks contribute no run-binding authority. Accepted immutable run bindings
persist with the inbox, snapshot, decision and intent in one transaction; the
event retains the full original receipt/time. A binding does not expire when a
permission does. Binding contradictions in historical inputs reject every affected
row independently of row order, including direct-versus-embedded contradictions.
Old replay databases are refused because cached v3 events may lack these bindings. Branch green never substitutes for group CI at
finality. An untrusted reviewer/issuer or disallowed origin cannot establish an
approval or an authoritative denial; historical classification shares these
exact authority predicates with eligibility.

Origins remain separate: `public` means normalized read-only API observations;
`owner_supplied` means a locally supplied owner decision; `inferred` and `unknown`
cannot admit; `synthetic` admits only with an explicit fixture policy and cannot
supply historical authorization. Public activity alone cannot authorize an action.
Source strings and configured principals are assertions supplied by the local
input author. This tool does not authenticate files or verify live permissions,
signatures, review actor identities or actual current GitHub state. All eligibility
and operation results are simulated only and must never be used as live permission.

SQLite follows Mill Board's `BEGIN IMMEDIATE` and revision-guarded atomic
state/event pattern: inbox deduplication, latest snapshot, decision, intent and
receipt and immutable CI-run bindings commit together. Identity hashes include
the stage, repository, PR, reviewed head and base. Queued-finality keys also
include immutable group SHA, `group_base` and ordered parents. `base` always
retains the original PR-tested base; it is never replaced by the group parent.
Each admitted group carries a verified `IntentLink` with the original pre-enqueue
snapshot, decision time, key and attributable receipt evidence. The canonical
evaluator re-verifies that original snapshot at its decision time. Its stage,
repository, PR, source head and original base must exactly match the intent key.
Receipt observation must follow the original decision and precede finality.
An advanced group parent requires explicit current trusted `base_advance`
permission scoped to both bases and that group. Otherwise
`base_advance_authorization_required` is an explicit hold for refreshed authority;
no authority is inferred from queue activity. Each group reports its verified
`pre_enqueue_key`, distinct from its own incarnation key. Mutable queue refs and attempt
numbers cannot identify an operation. Duplicate IDs with conflicting payloads
or equal revisions with different snapshots fail. Older revisions cannot revive
a hold/revocation or old head. New snapshots invalidate the current eligibility
of older intents without erasing their outcomes. A receipt for a prior group
updates only that group's operation. Early receipts are retained for later
reconciliation. Lost acknowledgement stays `unknown` under the same key; replay
never spends a new attempt. `pending`, `unknown`, `acknowledged`, `failed`, and
`removed` are simulation states. Terminal outcomes cannot be reopened by a late
ack. `simulated_actionable` requires current eligibility and `pending` state;
unknown outcomes require reconciliation. No retry timing/backoff is implemented.

The test suite exercises the user-facing CLI with a synthetic positive and every
negative fixture listed in [negative-fixtures.md](negative-fixtures.md). It also
kills separate processes immediately before/after each of the ten collision
transactions and replays on restart, comparing the entire result with the
uninterrupted execution. Synthetic fixtures use invented principal names and
owner decisions, with no private quotation.

Component inventory after source inspection:

| Existing authority/component | Reuse or reason to keep separate |
| --- | --- |
| Mill Board `src/sqlite.rs` | Reuse transaction, revision guard and temporary-database test patterns. Python stdlib SQLite keeps this tool dependency-free; no Board production schema/store is opened or migrated. |
| Mill Board `src/mergewatch.rs`, `src/github.rs` | Reuse pure-policy/forge-port boundary and explicit truncated/unknown evidence discipline. Live adapters are outside Phase 1; no duplicate live GitHub adapter. |
| Mill Board `src/receipts.rs` | Preserve decision/receipt distinction and record-before-delivery principle. BBP cryptographic approval receipts are a different protocol; this simulator neither signs nor pretends to verify them. |
| `.github/scripts/ci_plan.py` | Planner remains canonical for affected checks/tested tree/parent reuse. Offline policy validates normalized required-gate provenance; it does not reimplement the planner. |
| `.github/workflows/merge-queue-reaper.yml` | Read for lifecycle semantics; unchanged and never invoked. Ref existence alone is not immutable group evidence. |
| `.github/scripts/forgejo_pilot_bridge.py` | Reuse its immutable queued-head/parent provenance principle. Its live shadow writes and timestamp-based cohort attempt ID are not controller permission or durable operation identity. No import of its live adapter. |
| Nexus `nexus-workflow/src/webhook.rs` | Inspected; listener, secret checking and dispatch are outside offline scope. No webhook plumbing. |
| `rusty_retry/src/lib.rs` | Inspected; it computes randomized delay, not eligibility or safe repeat policy. No retries, sleep or new backoff implementation in this deterministic replay. |
| CI `plan-tests` | Reuses existing `test_*.py` discovery; no workflow edits. Normal `required-gate` remains the remote CI authority. |

[results/coverage.json](results/coverage.json) and both discrepancy CSVs are the
reproducible evidence report. See [evidence.md](evidence.md) for collection scope,
reconciliation, remaining gaps and Phase 2 recommendation. File hashes are in
[SHA256SUMS](SHA256SUMS); the replay also emits the canonical JSON input SHA-256.

Optional local owner observations can be joined without publishing private inputs.
See [supplemental-joins.md](supplemental-joins.md) for the input contract, existing
CLI flags, exact coverage joins and per-gate evidence recovery plan. Public-only
reports remain reproducible without those optional files.
