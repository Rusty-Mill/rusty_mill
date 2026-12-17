# One-shot observation adapter — implementation only

Home: `docs/integration-observe/README.md` on main after integration.
Tracking: Mill Board #1787; earlier slices #2281 and #2295 remain unchanged.
P2 tested-checkout contract: [card #1822 evidence](p2/README.md).
No card is taken or closed. No live invocation or observation run is authorized
or performed by this PR. All development inputs are synthetic.

`integration_services.observe_services` is the injected one-shot service entry.
It accepts `Config`, a disposable/local DB path, `GitHubReads`, `MillBoardReads`,
an explicit clock and optional `AuthorityBoundary`, with `opt_in=True, once=True`.
`GitHubReads` accepts an exchange and explicitly supplied `InjectedAuth` headers;
`HTTPSExchange` implements standard-library HTTPS reads. Artifact bytes use a
separate injected `ArtifactArchives` port and a privileged `ProducerBoundary`;
the producer verifier is unavailable by default. Absent archive injection is
explicitly
`artifact_download_reader_unavailable`. Importing these modules
performs no I/O. There is no credential discovery, environment-token lookup,
CLI live flag, actuator, scheduler, webhook or installed caller. Constructing a
client is not permission to invoke it against services. Activation needs a
separate coordinator decision.

The service source reads raw provider responses and creates its own normalized
facts; it does not accept input assertions that provenance was checked. The
existing default `integration_observe.py --fake-transport` path is still synthetic.
`integration_service_fixture.py --raw-fixture` exercises the actual service entry
with raw fake HTTP/RPC exchanges and a synthetic noncredential header. It cannot
select a production exchange or live verifier from a file. Its inert
`RawProducerVerifier` models synthetic producer authentication only.

`integration_replay.py` is the sole evaluator. `integration_shadow.py` is the sole
SQLite decision/receipt, deduplication/quarantine, frozen-label and cumulative
reporting implementation. The adapter shares one pending-journal and commit path
between both source implementations. Service policy disables synthetic evidence;
public facts and authenticated private attestations keep separate origins. The
shadow report's legacy `fixture_only` field describes simulated ledger behavior;
the enclosing adapter result identifies its source mode. No result operates a queue.

## Reproduce without network

Python 3.10+ and standard library on POSIX, from repository root:

```sh
python3 docs/integration-observe/build_fixtures.py
python3 -m unittest discover -s .github/scripts -p 'test_integration*.py' -v
scratch=$(mktemp -d)
python3 .github/scripts/integration_observe.py --once --opt-in --fake-transport docs/integration-observe/pre_enqueue.json --db "$scratch/shadow.db" --at 200
python3 .github/scripts/integration_observe.py --once --opt-in --fake-transport docs/integration-observe/pre_enqueue.json --db "$scratch/shadow.db" --at 201
python3 docs/integration-observe/reproduce.py --output "$scratch/results.json"
cmp docs/integration-observe/results.json "$scratch/results.json"
python3 docs/integration-observe/reproduce_services.py --output "$scratch/service-results.json"
cmp docs/integration-observe/service-results.json "$scratch/service-results.json"
sha256sum -c docs/integration-observe/SHA256SUMS
sha256sum -c docs/integration-replay/SHA256SUMS
sha256sum -c docs/integration-shadow/SHA256SUMS
```

The raw reproducer invokes the CLI through disposable storage. Its fixture builder
and exact raw REST/GraphQL/RPC shapes are in `test_integration_services.raw_fixture`.
`results.json` enumerates three synthetic admission controls (pre-enqueue, same-base
finality, independently authorized newer-base finality) and 94 negatives, with
input hashes, exact receipts, reasons and gaps. Zero differences/false admissions.
`service-results.json` records twelve raw service captures, all blocked, and raw
CI join controls at both stages. **These blocked captures are not admission
positive controls:** real Board declarations and default private verification
remain unavailable. The synthetic controls do not prove deployment readiness.

The reproducer byte-compares seven Phase 1 public report files and both Phase 2
reports, runs all four earlier replay fixtures, and compares both historical
window CLI outputs. Their immutable inputs/reports/checksums and earlier policy
coverage remain unchanged. No historical unknown is filled with synthetic grants.

## Read and provenance inventory

| Port / raw read | Mapping and checks | Unsupported join / consequence |
| --- | --- | --- |
| Repository, PR, main: REST repository, pulls, git/ref | Pin full name/immutable ID, source repository/head, main/base, author/open/draft/conflict; repeat PR/main fences | Deployment freshness/access not exercised; null mergeability blocks |
| Reviews and timeline: paginated REST | Exact review PR URL, actor/commit/state/time; dismissal references review ID; no comment/body permission inference | Incomplete or malformed history blocks; no real history fetched |
| Threads: fixed `ObservationThreads` GraphQL | Pinned repository database ID, complete cursor pagination, unresolved threads conservatively block | Schema/access and retention need separately authorized verification |
| Queue: fixed `ObservationQueue` GraphQL | Exact PR, immutable entry ID and group SHA, complete ordered parents `[group_base, source_head]`; separate commit read | Deployed queue fields/permissions unproven; missing fields/null parents block finality |
| CI: REST head check-runs, workflow runs, run detail, exact attempt jobs | Pin app ID/slug, workflow ID/path, event/head/repo; select latest run_number without success filtering; check-suite and check-run URL bind latest run/attempt/executed job | Newer queued/failed run cannot be replaced by an older green gate; ambiguous/changed attempts block |
| CI tested artifact: run artifacts and injected archive port | Artifact workflow_run ID/repository/head and size budget, exact artifact ID; verify documented SHA-256 archive digest when present, require one unambiguous tested-tree record, then immutable commit/tree/parents | Existing GitHub connector download operation plus trusted bounded materializer can be injected. Default unavailable; generic API reader never follows redirects. A separate authenticated producer/required-job/attempt verifier is mandatory for every attempt; default unavailable |
| PR tested commit | Manifest names the actual immutable checkout; fetch its Git object and match tree and ordered tested-base/source-head parents | Current synthetic merge ref and provider head are separate identities. Legacy artifacts and unbound job/attempt records remain unknown; no inference from refs/times |
| Dependency: merged PR, merge commit, compare merge...applicable_base | Require exact declared source head, second merge parent, immutable merge commit and ancestry in PR tested base or finality group base; repeat dependency/commit/ancestry at end fence | Squash/rebase or unsupported source binding blocks; a merge elsewhere is insufficient |
| Board: existing authenticated `card_get(id, history='all')` RPC injection | Read actual card ID/number/rev/project, claim, comments and resolved references/log blocker; hash raw card and fence revision/content | Existing Board scope is free text and deps are card UUIDs. It does not prove immutable PR/head, complete explicit hold coverage or dependency PR/head declarations. These three joins prevent evidence-complete observation/admission. No endpoint or structured declaration is invented |
| Private authority: injected authenticated reader plus privileged verifier | Verifier receives immutable operation/time/coverage context and a boundary-local issuance capability; deep-frozen verified payload, configured issuer, exact operation, revocation coverage; canonical evaluator still checks action/expiry/scope/current holds/original intent/base advance | No existing authenticated private receipt interface was found. Default boundary is unavailable and prevents evidence-complete observation/admission. JSON verified flags, fixture hashes, issuer strings, comments or a reader's raw assertions cannot issue a verification result |
| Authority fences | Repeat Board revision/hash and authenticated owner sequence/hash, including captures already blocked by unsupported joins; persist highest observed revisions | ABA revision changes block even if visible holds return to original values. Monotonic revision/sequence contract must exist; absence blocks |

The Board contract is grounded in `crates/apps/rusty_mill_board/src/api.rs`
(`card_get`) and `domain.rs` (`Card`/`Comment`). `CardGet` invokes only that existing
read interface; it does not discover a service URL or acquire credentials. The
reserved `.invalid` Board/owner names in the normalized fixture envelope are
logical port identifiers, never production HTTP targets. Actual HTTP uses only
`api.github.com` with a path/query allowlist and fixed GraphQL operations.

Private verifier injection is privileged application trust setup. A deployment
must provide an existing authenticated, revocation-aware implementation and its
issuer/monotonic revision guarantees; this PR does not invent cryptography or an
owner service. No input-file option can install the verifier. Original intent is
bound and evaluated at its original decision time, independently from current
finality authorization. Newer group bases require a separate exact scoped grant.

## Artifact handoff

[GitHub documents archive download as a 302](https://docs.github.com/en/rest/actions/artifacts#download-an-artifact),
with a short-lived Location URL. It is not a direct 200 ZIP API. The raw fake
exchange now returns that 302 shape. `RawArtifactDownloads` simulates the existing
connector's handling and returns an opaque synthetic materialized-file reference;
it does not follow a URL. Fake materialized ZIP bytes live separately from HTTP
responses. No synthetic 200 ZIP represents production behavior.

`ConnectorArtifactArchives(download, materialize, clock=explicit_clock)` wraps the already-supported
GitHub `download_workflow_artifact(repo_full_name, artifact_id)` read operation.
The injected trusted connector owns its existing exact download operation;
`materialize(reference, max_bytes=..., deadline=...)` must be an already-authorized
bounded file reader. No such clients are discovered/installed or invoked live by
this PR. The port receives only fixed repository/run/artifact identity, digest and
bounds, never the generic GitHub authorization header or a redirect URL. Wrapper
failures are sanitized. References and signed URLs are not retained in audit,
reports, checkpoints or ledger. Generic redirects remain refused.

The authenticated artifact list binds its immutable artifact ID to the selected
run/head/repository, and oversized metadata blocks before downloading. The returned
archive must match the provider `sha256:...` digest when present; malformed or
conflicting digests fail closed. Legacy missing digests remain explicitly null in
provenance, relying on the trusted exact artifact reader for byte identity. Exactly
one legacy tested record and one `tested-checkout-v1.json` manifest are required;
unsafe members, duplicate ZIP names and duplicate JSON keys are rejected. The
archive digest, artifact/run IDs and provider digest are
retained as provenance, not download URLs. Rerun attempt attribution remains an
independent activation gap requiring the P2 privileged producer verifier for
every attempt; see [the evidence contract](p2/README.md). A caller without the
authorized connector/materializer
must leave this injection unavailable; it cannot enable general cross-host egress.

## Bounds, fences and recovery

At most 80 named reads and 160 underlying HTTP calls per pass, ten pages of 100
records and one MiB per body/member. The 30-second bound is an **admission
deadline**, not a transport cancellation guarantee. Raw REST Link
headers are pinned to exact expected next paths on the same host; keyed API
collections must match stable `total_count`. GraphQL errors, partial/missing
pages, conflicting overlap, identity disagreement and unsupported fields block.
Exact overlaps deduplicate by immutable ID. GitHub HTTP, artifact, Board and
private reads are checked before/after calls; late results are rejected and no
subsequent adapter-owned source call starts after the admission deadline. The
artifact wrapper also checks between connector download and materialization; it
requires an explicit clock when a deadline is present. Completion time stays
the actual completion time even on overrun. The built-in HTTPS 15-second socket
timeout is an inactivity bound, not an absolute wall-clock limit. Injected
exchanges, connector downloads, materializers, Board RPC and private reader/verifier
clients (including any internal subcalls) must supply their own finite runtime/resource bounds. In particular the
existing connector API does not expose a cancellation/deadline parameter; this
wrapper cannot promise it returns within 30 seconds. A future run needs an approved
bounded-client execution contract. No thread/process watchdog or timeout service is
introduced here. Fixed GET routes and two fixed
read-only GraphQL queries are the only exchange operations; no arbitrary query,
mutation route or cross-host redirect is available.

No sleep/retry loop exists. 429/503 stops with bounded 1–60 second Retry-After;
the committed journal enforces it on later invocations. This avoids duplicating
`rusty_retry`. State evidence expires after 60 seconds, review/CI after one hour
from original fact time, grants at explicit expiry capped at one hour. Completion
time is the evaluation time, including late responses, not the admission deadline. New polls do not renew old
facts. These conservative bounds are not an approved live policy/cadence.

The one-shot entry takes a local advisory writer lock. Before ledger application,
it atomically fsyncs a private pending observation; only after the existing ledger
transaction commits does it advance the checkpoint and revision floors. Restart
before/after commit replays the same ID/body without new source reads. Expiry is
re-evaluated without a new event. Cached or late frames cannot clear newer holds;
conflicting same-ID observations use existing quarantine. Missing committed DB or
checkpoint is refused. Adapter version 2 rejects version-1 sidecar scope; use a
new disposable DB, not a silent migration. Earlier fixture entry points unchanged.

A checkpoint retains at most 128 frame hashes/revisions and request/provenance
hashes; exhaustion stops. Pending evidence remains local until acknowledged.
Private raw receipt envelopes and credentials are never serialized as provenance.
Mapped private evidence may exist in the local pending/ledger files; those must
remain private. New DB/journal files are 0600. Operators would use a 0700 directory
and restrictive umask under a separately approved retention protocol.

## Validation and future dry protocol

The existing 18 adapter protocol tests plus 16 raw service tests cover both stages,
newer-base positives, stale/foreign/dismissed reviews, unbound/revoked/expired
receipts, holds, dependency ancestry/end fences, latest CI provenance, artifact 302 handoff/digest/duplicate-record checks and
client admission deadline overruns, incomplete
and overlapping reads, revision ABA, rate/backoff, scopes/write refusal,
crash/restart/lost acknowledgement and expiry without events. Every authored
synthetic negative is enumerated in `results.json`. Raw tests deliberately keep
unsupported Board/private joins blocked. No real endpoint, credential, private
receipt, queue schema, elapsed run or operational benefit was verified.

Reuse: Phase 1 typed evaluator/identity/evidence, Phase 2 ObservationSource/SQLite/
receipts/reports, CI planner's `TESTED_RECORD_FILE`, Board's existing read contract,
and the Forgejo bridge's immutable parent/checkpoint-last pattern. No retry or
eligibility implementation is duplicated; no external dependencies or earlier
source/automation changes.

Design only: a future coordinator-approved run must pin source/head/profile,
permitted reads, private verification, supported completeness contracts, start/end,
retention and an independently frozen label inventory before predictions/outcomes.
Stop on unsupported joins, clock rollback, identity/authority disagreement,
revision conflict, missing pages, unverifiable grants, unexpected writes, rate or
retention exhaustion. Preserve current/cumulative discrepancy denominators and
old receipts. A source floor is not permission to restart after an integrity stop.
No seven-day or shorter observation, queueing, rollout or throughput claim follows
from this implementation or its synthetic evidence.
