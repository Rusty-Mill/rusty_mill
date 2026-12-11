# One-shot observation adapter — source implementation only

Home after integration: `docs/integration-observe/README.md` on `main`.
Tracking: Mill Board #1787; earlier source slices are PRs #2281 and #2295.
No card is taken or closed by this PR.

This is a local, explicit opt-in `ObservationSource` implementation with named
GitHub, Mill Board and verified-owner read ports, a bounded fake transport, source
normalization and crash-safe delivery into the existing shadow ledger. The
normalized read-port contracts below are **not raw vendor HTTP responses**.
No production HTTP/service transport, credentials, private signature verifier,
actuator, webhook, scheduler or deployment is supplied. `fixture_only=False`
is rejected before reading; there is no live CLI option. Reserved `.invalid`
hosts deliberately stand in for unproven private-service addresses. This slice
cannot activate observation. No live adapter read or elapsed observation occurred.

`integration_replay.py` remains the sole eligibility evaluator. The unchanged
`integration_shadow.py` owns SQLite decisions, receipts, immutable provenance,
quarantine, frozen-label comparisons, material-case accounting and reports. The
existing fixture entry points and their committed files/checksums are unchanged.
The new entry point never enqueues, writes labels to a service or decides that a
recorded merge/enqueue was permitted. All positive results here are simulated.

## Reproduce

Python 3.10+ on POSIX, standard library only, from the repository root:

```sh
python3 docs/integration-observe/build_fixtures.py
python3 -m unittest discover -s .github/scripts -p 'test_integration*.py' -v
scratch=$(mktemp -d)
python3 .github/scripts/integration_observe.py --once --opt-in --fake-transport docs/integration-observe/pre_enqueue.json --db "$scratch/shadow.db" --at 200 > "$scratch/first.json"
python3 .github/scripts/integration_observe.py --once --opt-in --fake-transport docs/integration-observe/pre_enqueue.json --db "$scratch/shadow.db" --at 201 > "$scratch/expired.json"
python3 docs/integration-observe/reproduce.py --output "$scratch/results.json"
cmp docs/integration-observe/results.json "$scratch/results.json"
sha256sum -c docs/integration-observe/SHA256SUMS
sha256sum -c docs/integration-replay/SHA256SUMS
sha256sum -c docs/integration-shadow/SHA256SUMS
```

Both `--once` and `--opt-in` are required. Input must declare `fixture_only: true`.
`--at` is explicit UTC epoch seconds (200/201 are synthetic test times). A repeated
identical capture file produces no new read or observation; the second command
re-evaluates expiry in the same ledger. The owner approval expires at 201 and
blocks the current decision without changing the old receipt or intent marker.
Each capture is one PR in Rusty-Mill/rusty_mill targeting `main`; source profile,
card, immutable repository/app/workflow IDs and policy are pinned to that database.
A nonempty ledger without its adapter checkpoint is refused; missing committed
ledger data is never silently recreated from a stale checkpoint. New DB and
journal files are private (0600). Changing the PR or trust profile needs a separate disposable database; changing
stage for that PR is supported with a fresh frame and independently bound grant.

`results.json` contains every one of the three stage controls and 92 named negative
cases, input hashes, canonical receipt IDs, reasons and capture gaps. It records
zero disagreements and zero false admissions. Separate protocol tests exercise
Codex receipts, a real prior local simulated receipt followed by authorized
newer-base finality, restart, hold/revocation history and failure boundaries.
This corpus is not a set of independent real-run labels or operational evidence.

The reproducer also executes all four earlier Phase 1 fixture entry points,
rebuilds and byte-compares all seven committed public window report files,
compares both window CLI results, and byte-compares both Phase 2 reports. It
never collects replacement historical facts or replaces unknown historical gates
with synthetic approvals. Earlier incomplete policy coverage remains incomplete.

## Named read contracts and provenance inventory

Every read has a fixed operation, host, repository, scoped subject and page.
There is no arbitrary URL, verb or query argument. Unknown operations (including
writes), foreign subjects/hosts/repos, redirects, GraphQL errors and truncation
stop the capture. This is enforced before evidence is mapped. An HTTP 200 or an
empty array alone never asserts completeness. The synthetic envelope carries
repository ID, local capture ID, explicit read time, terminal completeness and
next-page marker; these envelope fields are not claimed to exist in vendor APIs.
A local capture ID is not a server-side atomic snapshot guarantee.

| Named port read | Facts joined before mapping | Live proof / activation status |
| --- | --- | --- |
| `github.repository` | Full repository name, immutable ID, default `main` | Pinned operator profile; actual production values not used here |
| `github.pull`, `github.main` | Full PR head/repository ID, base ref/SHA, open/draft/conflict/author; independently read main SHA; repeated end fences | Vendor field projections and server freshness not exercised; unknown conflict stays unknown |
| `github.timeline` | All paginated immutable event IDs/times; dismissals refer to review ID, not temporal proximity | Dismissal-field projection/completeness and retention must be proved; old queue activity is not authority |
| `github.reviews` | Review ID, actor, exact commit, state and submitted time; independent trusted actor checked by canonical evaluator | [Formal review API](https://docs.github.com/en/rest/pulls/reviews) is documented; issuer/head joins and normalization need read-only verification |
| `github.threads` | Complete resolved/blocking declarations, repeated end fence | Blocking semantics and complete GraphQL pagination are unproven; missing fields stop capture |
| `github.queue` | Immutable entry/incarnation ID, group SHA, source-head binding, ordered parents; independent commit read | Existing bridge source demonstrates headCommit/parent reads, but production entry-ID/source binding and schema completeness remain gates; null timeline head is never repaired |
| `github.ci` | Pinned repo/app/workflow IDs, exact path/event/head/base, selected required run/attempt, complete executed jobs and required-gate ID/status/conclusion; end fence | [Check reads](https://docs.github.com/en/rest/checks/runs) and [attempt jobs](https://docs.github.com/en/rest/actions/workflow-jobs) are documented; a complete latest required-check/run/app/workflow/attempt join is unproven |
| `github.commit` | Exact SHA/tree/ordered parents; PR tested commit is `[tested_base, source_head]`, group commit is `[group_base, source_head]` | No named ref or run head alone proves the executed tree |
| `github.dependency` + commit | Declared dependency PR/required source head, exact merged source head and merge commit whose second parent is that head | Must prove merge-method/head relationship from authorized reads; no merge outcome is approval |
| `board.card` | Exact card ID/revision, repo/PR/head declaration, claims, explicit holds/blockers and dependency heads; repeated end fence | Real Board host, read endpoint and structured declaration/hold/claim coverage projection are unproven; never convert absent fields to empty all-clear |
| `owner.verified_receipts` | Issuer, original reference, full immutable operation/action, issued/expiry/revoked state, complete revocation and hold coverage, independent scoped review receipt, original intent receipt, separate base-advance grant | Only a visibly named **fixture digest** stand-in exists. It is not a signature, issuer authentication or a real private receipt verifier. Real verification and original-receipt authentication are mandatory activation gates |
| `owner.fence` | Verified receipt stream version and full record hash | Production monotonic version/revocation/hold-coverage guarantees are unproven |

The approved scope does not allow probing these services through this adapter,
requesting credentials or enlarging permissions to close those gates. Documentation
of an API does not prove this deployment's access, field support or complete
history. A production backend and every unsupported join require separate source
review and activation approval; none can be enabled by a flag in this PR.

The private fixture receipt binds its action and raw operation identity without
repairing its scope. `enqueue`, `finalize`, `review` and `advance_base` are distinct.
Revocation/unknown state, wrong issuer, expiry or missing original reference never
becomes permission. Its hold coverage binds the exact Board revision and hashes
of the captured timeline/reviews/threads. Claims/dependencies/holds/revocations
must explicitly be complete. The public formal review proves the source head;
it grants no owner authorization or approval of a newer base.

Pre-enqueue requires PR CI against the independently confirmed current main.
Queued finality keeps the **original tested PR base** separate from the protected
group first parent/current main. It independently requires merge_group CI, an
attributable original intent evaluated at its original time and a separately
scoped base-advance approval when the bases differ. Neither a branch check nor a
later merge result substitutes for group finality.

## Bounds, identity fences and recovery

A pass allows at most 80 named reads, ten pages per collection, 100 rows per page,
one MiB per reply and a 16 MiB fixture transcript. Exact duplicate overlap is
deduplicated by immutable record ID; conflicting copies fail closed. Pagination
must explicitly terminate; no page truncation is accepted. Source read times must
fall within a 30-second capture span and never regress behind a committed capture.
PR/main/card/owner and the timeline/review/thread/CI collections are fenced again
at the end. Any observed change blocks that capture, not just changed PR heads.
These checks detect observed races; they do not invent cross-service snapshot
isolation. Unavailable consistency guarantees remain activation gates.

Freshness is conservative: capture-derived state expires after 60 seconds;
review and executed-CI facts expire at source time plus one hour; verified grants
use their explicit expiry capped at one hour from issue. Reading an old success
again does not reset its execution time or renew approval. These are synthetic
source-slice bounds, not an approved production policy or observation cadence.

There is **no retry loop or sleep**. A 429/503 ends the pass with blocked evidence
and a strictly bounded integer Retry-After (1–60 seconds); a subsequent invocation
before the persisted deadline is rejected without source reads. Other statuses
stop. This deliberately avoids copying Rust's existing `rusty_retry` algorithm
into Python. No timer, workflow dispatch or scheduling mechanism is added.

The local sidecar is a delivery journal/checkpoint, not a second eligibility or
operation ledger. A POSIX advisory lock provides one adapter writer per DB and
releases automatically after process death. Do not mix fixture CLI writers and
adapter writers for the same database during a future run. Existing shadow SQLite
transactions remain the authority for committed application. The protocol is:

1. Capture a fully scoped frame, or explicitly map failed coverage to unknown
   state/holds/dependencies with a diagnostic blocker. The canonical evaluator
   decides eligibility; the adapter never implements a second admission policy.
2. Persist the exact pending observation with stable repo/PR/stage/capture delivery
   ID and source revision, using private atomic temp-file/rename/fsync publication.
3. Invoke the existing shadow ledger transaction. Commit/checkpoint advancement
   never precedes this commit. Test-only `--crash-at before_commit|after_commit`
   exits at the ledger's actual boundaries.
4. After commit, advance the source checkpoint and clear the journal. Lost
   acknowledgement replays the exact pending ID/body, with **zero source reads**,
   before accepting another frame; it does not spend another intent or revision.
   The report identifies the processed capture, `delivery_mode` and
   `recovered_pending` status; cached frames are not fresh reads or observations.

Old frame delivery is idempotent and cannot replace a newer known hold or
revocation. A reused frame with contradictory facts is reconciled through the
existing shadow ledger's quarantine. Source Board/owner versions are monotonic;
a different hash for the same authoritative version requires a strictly newer
version before that source is usable again. These ingress version floors never
clear a ledger quarantine or infer a hold release. Incomplete captures also retain
already seen authoritative version fences. Source time/version rollback remains
blocked even if old event pages are otherwise well formed.

At most 128 frame hashes/revisions and their named-read provenance hashes are
retained in a checkpoint. Reaching that
bound stops instead of silently evicting deduplication history. Pending payloads
are retained until acknowledged; committed sidecars retain hashes/versions and request provenance only,
not raw owner records. Shadow receipt/history retention remains unchanged.

## Reuse and limits

- Reused directly: Phase 1 typed records, canonical JSON/hashes, identity and pure
  evaluator; Phase 2 ObservationSource/normalization, ledger transaction,
  idempotency/quarantine and current/cumulative audit/reporting; CI planner's
  canonical `TESTED_RECORD_FILE` constant and tested-tree/first-parent semantics.
- Read before implementation: Forgejo bridge's immutable queue-head binding and
  checkpoint-last recovery. Its pushing/PR creation and token readers are not
  imported. The existing merge-queue reaper mutates CI and inspects mutable refs;
  it is not an observation adapter and is left untouched. The Board SQLite code
  and existing disposable SQLite tests informed transactional/test patterns.
- No Rust retry or another HTTP framework is embedded. No packages, workflows,
  existing automation, credentials or service configuration change.

Every enumerated negative and its exact source gap/canonical reason is in
`results.json`; the executable fixture mutations are in
`.github/scripts/test_integration_observe.py`. They cover stale/foreign/dismissed
and self reviews; blocking threads; expired/revoked/unbound/incomplete owner and
Codex evidence; holds/claims/dependencies; wrong CI repo/app/workflow/event/head/
base/attempt/job/artifact/parents; missing original intent and invalid base advance;
foreign/mixed/partial/redirected reads and incomplete pagination. Protocol tests
also cover overlap, duplicate/late records, all budgets, authority fences,
no-write/live-transport rejection, one writer, bounded backoff, restart/lost ack
and expiry without new events. No negative fixture admits.

## Dry operating protocol — design only, not activation

Before any future run, obtain a separate explicit bounded read-only go/no-go with
an immutable source/code/profile pin, permitted hosts/operations, start/end,
private issuer verification, source completeness evidence and privacy/retention
plan. No seven-day (or shorter) observation is approved here. Do not broaden
access or permissions to make an unsupported source work.

A future approved operator would use a private directory (0700), restrictive
umask, private DB/journal/report files (0600), one writer, explicit evaluation time
and bounded capture inventory. Prove the chosen cadence fits retention first;
128 checkpoints are not a promise of seven days of observation. Keep private
receipt references/payloads out of public commits, logs and CI. Preserve original
receipts and discrepancy denominators; independently freeze real labels before
predictions/outcomes. Stop on clock rollback, identity/authority disagreement,
incomplete pagination, unsupported fields, unverifiable grants, unexpected writes,
rate-budget exhaustion or retention exhaustion. A source revision floor is not
permission to resume a run stopped for an integrity issue: the coordinator must
reconcile it under the separately approved protocol. This is a design checklist,
not a scheduled task, permission to observe, or a throughput/effort-gain claim.
