# Operational qualification wiring — source only

Home: `docs/integration-observe/qualification/README.md` on main after integration.
Parent tracking: Mill Board #1824. Implementation work order: David Bailey,
December 15, 2026, 15:53 CT. No child card number is claimed. The connector has
an authenticated sign-in but this task has no registered agent session; creating
a new identity is outside the work order. The project card listing was checked
and contained no qualification child. No Board write was attempted.

This is an incomplete operational qualification, delivered as a draft for
independent exact-head review. It does not establish activation readiness.
The implementation base is `b345bc8ac` on `Rusty-Mill/rusty_mill` main.
No live observation, canonical owner read, producer activation, canary, queue
operation, deployment or operator publication was performed.

The workflow integration base is now pristine main commit
`3e8cff462dc439a1acb8df9f45d003a483c7c137` (#2428). Its untouched `ci.yml` was
read before the branch merge and has SHA-256
`9c4672544f461b44225c819054d0f1a7dadbddf62a7054797fbd0af06348319f`.
Removing exactly the disabled qualification hooks and source switch from this
branch reproduces those pristine bytes. Board WASM build/smoke steps, jobs,
matrices, skips, permissions, artifacts and the required gate are preserved.
The accepted offline source review baseline remains
`99c4541a18688930dfd303d750b1925f1b0fd3a3`; this integration update needs fresh
targeted review and ordinary CI. The source checksum for `ci_plan.py` follows
the already-merged #2428 planner change; fixture/report hashes are unchanged.

## Invocation and trust

`.github/scripts/integration_qualification.py::invoke` is a private one-shot
application hook. There is no operational CLI, fixture option, scheduler or
installed queue caller. Default `enabled=False` returns before clock, path,
client or storage access. Explicit `enabled=True, opt_in=True, once=True` still
requires trusted application wiring; those arguments confer no authorization
to contact services. A later approval is required before any installed caller.

The hook pins repository `1347460591`, `Rusty-Mill/rusty_mill`, `main`,
`pre_enqueue`, workflow `343040942`, `.github/workflows/ci.yml`, Actions app
`15368` and the existing `required-gate` reader. An application-owned `Profile`
pins PR number/native id, source-card UUID, full head/tested base, independent
reviewer allowlist and single owner/audience/policy/epoch. The candidate's raw
provider identity/head/base is checked on every candidate read, including the
end fence. Dependencies continue through P1A's exact native identities and the
existing immutable merge/ancestry readers.

`ReadPorts` is privileged Python application setup, not an assertion that a
transport authenticated itself. It supplies the existing read-only GitHub
exchange and explicit auth, authenticated Board card/projection ports, canonical
P1B current-read port, bounded artifact reader and optional existing P2 verifier.
No JSON/file/environment option can install these. No port is discovered and no
credential is loaded, printed, broadened or substituted. The caller must supply
read-only credentials; this code cannot prove a token's effective permissions
without a separately approved deployment check.

P1A normalization and complete revision/history/candidate/hold/dependency checks
reuse `MillBoardReads`; P1B reuses `_CanonicalAuthority` and `AuthorityBoundary`.
The current-read port must authenticate the existing canonical lifecycle and
retain its independent signature/sequence/time floor durably before returning.
The Python verifier's in-memory floor is explicitly insufficient for that duty.
No key, journal, policy, epoch, declaration, grant or identity is initialized.
Absent or invalid evidence fails closed through the existing service adapter.

The hook reuses #2318's service source, #2281's sole evaluator, #2295's sole
ledger/checkpoint and #2416's advisory projection. It requires a pre-provisioned
private caller-owned POSIX directory and refuses public permissions, links and
multiply-linked store files. It creates only the existing private ledger,
checkpoint and lock names. The directory must be dedicated to this operation
and outside live stores. Namespace replacement by another process with access
to that directory is outside this precondition. Before consuming a pending or
cached delivery, the existing writer lock protects a check of its full profile
fingerprint: configuration, PR number/native id, card UUID, head/base, reviewer
allowlist and owner/audience/policy/epoch must match. The original capture checked
the native PR id against the raw provider response; binding that capture to the
complete active profile preserves that exact PR evidence on recovery. A pending
delivery must also match the exact ticket, capture id and stage. A mismatch fails
before source reads, opening the ledger, composing a report, consuming the pending
record or advancing floors/checkpoint state. There is no silent rebind or repair.
Matching recovery keeps the original immutable delivery; it does not renew its
authority. Duplicate capture IDs reuse historical evidence; a new capture ID is
needed for new reads. Qualification rejects a changed-profile cached ID before
recapture; other adapter callers retain their existing conflict/quarantine rules.
An incompatible pending delivery must remain retained for explicitly reviewed
reconciliation, rather than being discarded to make a new request fit.

Reports are returned to the private caller only. No UI, queue or operator port
exists. Native queue-entry attribution and protected-group attribution remain
separate `UNKNOWN` values. P3 #1823 remains blocked.

## CI work-boundary and aggregation hooks

Every existing required work job has a guard on the workflow source constant
`RUSTY_MILL_QUALIFICATION: 'false'` immediately after checkout and before its
subsequent work. The existing gate has a similarly disabled checkout/aggregation
hook. The constant never reads repository variables, inputs or event fields.
`ci_qualification.py` has a second source constant `ENABLED = False`, with no
enable flag, environment override or dispatch.
Removing the hooks reproduces the base workflow byte-for-byte. Existing triggers,
permissions, matrix selections, needs/gate checks, reuse/retry and uploads remain
unchanged while disabled. No new dependency or signing service is introduced.

`capture` calls the existing clean actual Git checkout helper, retaining commit,
tree and ordered parents separately from the provider head. Its local result is
untrusted data. `aggregate` joins explicit executed receipts and planned skips
against the exact attempt's provider jobs and tested workflow gate dependencies
using P2 `verify_record`. It builds the unchanged legacy file alongside
`tested-checkout-v1.json`, then requires the existing privileged ProducerBoundary
to authenticate the exact archive/artifact, producer and complete manifest before
returning bytes. Missing authentication returns no accepted artifact. Reuse,
partial retries and inherited earlier-attempt jobs remain UNKNOWN.

**The hooks cannot produce authenticated hosted evidence yet.** Even changing
both constants makes the CLI stop with the exact missing capability, rather than
write or upload unauthenticated evidence. The functional helpers are exercised
with disposable real Git and existing synthetic producer ports, not with a
production trust implementation.

## Remaining gates and capabilities

| Capability | Present source path | Remaining gap |
| --- | --- | --- |
| Fixed GitHub reads | Existing REST allowlist, fixed Threads/Queue GraphQL, explicit auth, bounds and fences | Read-only credential scope, deployed schema, freshness/access untested; no live reads authorized |
| Bounded archive reads | Existing connector/materializer injection | No production connector/materializer supplied or invoked |
| Authenticated Board P1A | Existing `card_get` plus unregistered Rust projection and existing Python checks | No installed authenticated projection transport; existing endpoints/permissions unchanged |
| Canonical owner P1B | Existing Rust lifecycle, Python canonical boundary and explicit current-read injection | No installed cross-process authentication or independent durable-floor transport; no bearer receipt/typed flag substitutes |
| Per-job P2 proof | Actual checkout helper, complete attempt/job contract, existing producer verification | No authenticated executed-job-id/matrix/checkout-to-upload/immutable-artifact/attempt binding; run metadata and payload hashes are insufficient, even for attempt one |
| CI gate assembly | Constant-off work/gate hooks and authenticated aggregate helper | No authenticated capture distribution, skip-plan source, post-upload artifact attribution or production verifier; artifact id is only known after upload; shallow checkout history may be incomplete |
| Private local persistence | Existing ledger, pending journal and checkpoint, private POSIX preflight | No live-store access, restore exercise or operational floor recovery; Windows invocation is unsupported |
| Remote writes | None in invocation or helper interfaces | No enqueue, merge, comment, declaration, grant, dispatch, permission or publication port |

No new network API is exposed. Any future P1A/P1B route, producer integration or
credential scope change needs separate review/approval before exposure. Installing
those implementations is not authorized by merely constructing this hook.
These missing trusted interfaces prevent an end-to-end authenticated operational
positive today; synthetic positives do not discharge that blocker.

Existing interfaces that can be pointed to in source review, without installing
or invoking anything, are:

- `integration_readers.HTTPSExchange` and `GitHubReads`: fixed allowlisted reads
  with explicitly injected auth; neither discovers a credential.
- `MillBoardReads.card` calls the existing authenticated `card_get` path. Its
  projection port expects the P1A result from `api::pr_source_model` in
  `crates/apps/rusty_mill_board/src/api.rs`. That model remains unregistered;
  an existing card response alone cannot substitute for its complete projection.
- `_CanonicalAuthority.boundary` accepts an injected current-read port. The
  existing Rust `owner_authority::Lifecycle::snapshot` and independently retained
  `Floor` are private source interfaces, not a remotely callable read service.
  Standalone receipts, JSON trust flags and Python memory floors do not replace
  authenticated canonical reads and durable prefix/time-floor retention.
- `ConnectorArtifactArchives` wraps the existing exact artifact download and
  bounded materializer interfaces. `ProducerBoundary` still requires a privileged
  independent verifier for the immutable archive, job/plan/matrix and attempt;
  run metadata and our local aggregate helper cannot issue that proof themselves.

None of those pointers establishes production authentication, transport
availability, permissions or durability. This correction installs no port,
route, signer, key, grant, floor service or artifact producer. Missing bindings
continue to fail closed.

## Capture capacity and seven-day endurance prerequisite

The existing checkpoint retains at most **128 distinct capture tickets per
ledger**. The offline entry-point control fills all 128 using fresh synthetic
captures, then proves that capture 129 raises `checkpoint_retention_full` before
source reads or any retained-file change. It also proves a duplicate can be
re-evaluated at capacity, but performs no new reads and becomes missing/stale at
expiry. A duplicate is historical evidence, never refreshed revocation coverage.
No cap, eviction policy, retention infrastructure or schedule is changed here.

At a hypothetical 20-minute cadence, seven days of continuously tracking one PR
requires `7 * 24 * 60 / 20 = 504` fresh captures. The current 128-ticket capacity
is insufficient and is a **seven-day readiness blocker**. No such cadence is
installed or modified by this work. Clearing checkpoints, rotating disposable
ledgers or reusing IDs would not demonstrate continuous retained history.

Before any separately approved seven-day qualification, an independently reviewed
retention/recovery design must pass an endurance acceptance test of at least 504
distinct fresh captures for one continuously tracked PR, with restarts before
commit and after lost acknowledgement. It must retain deduplication/conflict
identity, monotonic Board and owner floors, exact active-profile binding and
revocation freshness throughout, reject old-floor restores and profile changes,
and never substitute a cached delivery for a fresh current canonical read.
The current implementation cannot pass that criterion; its verified limit is
128. A future retention change requires separate approval and review.

Reproduce the current boundary without network or a schedule:

```sh
PYTHONPATH=.github/scripts python3 -m unittest \
  test_integration_qualification.QualificationTests.test_checkpoint_128_capture_boundary_and_duplicate_is_not_fresh -v
```

## Deterministic validation

```sh
python3 -m unittest discover -s .github/scripts -p 'test_integration*.py' -q
python3 -m unittest discover -s .github/scripts -p 'test_ci*.py' -q
python3 -m unittest discover -s .github/scripts -p 'test_*.py' -q
python3 docs/integration-observe/reproduce.py --output /tmp/qualification-normalized.json
cmp docs/integration-observe/results.json /tmp/qualification-normalized.json
python3 docs/integration-observe/reproduce_services.py --output /tmp/qualification-services.json
cmp docs/integration-observe/service-results.json /tmp/qualification-services.json
python3 docs/integration-observe/p4/reproduce.py --output /tmp/qualification-p4.json
cmp docs/integration-observe/p4/results.json /tmp/qualification-p4.json
python3 .github/scripts/changes.py check
```

Tests exercise the actual invocation with fake authenticated ports and disposable
private persistence; sockets are forbidden. They cover positive evidence, missing
or wrong exact identities, head/base/scope/owner pins, stale/expired/revoked owner,
incomplete projections, dependency changes and end-fence revision changes, wrong
CI workflow/event/job/attempt/checkout/artifact, incomplete work and ancestry,
reuse, duplicates/conflicts, both crash boundaries, old floors, default-off/no-I/O,
private-path refusal and remote mutation refusal without any dry-run switch.
Matching and changed-profile retries cover every profile pin at both before-commit
and lost-ack boundaries, plus cached deliveries, with byte/inode/write-time
inventories proving refusal preserves the pending record, ledger and floors.
The CI tests exercise real disposable clean/dirty Git capture and aggregate ZIP
bytes with the existing synthetic immutable-archive producer verifier. Legacy
offline reports must reproduce unchanged. No blind live cohort was collected.

## Future canary preflight and rollback checklist — not authorization

- Obtain independent exact-head review, green ordinary required CI and a separate
  owner decision defining permitted evidence, principals, exact candidates,
  blind labels, pause/stop controls and at least 30 materially distinct live cases.
- Verify the missing authenticated transports and independent floor restore
  behavior; approve any newly exposed API and credential scope separately.
- Resolve the 128-capture capacity blocker through a separately reviewed design
  and pass the seven-day endurance criterion above; do not reuse stale captures,
  clear retained history or change the cadence to conceal exhaustion.
- Independently prove job/work-boundary, matrix/skip and exact artifact/attempt
  provenance. Test complete retries, inherited attempts and unsupported reuse
  without weakening UNKNOWN. Confirm full actual checkout ancestry is available.
- Provision an isolated private persistent POSIX directory and retained canonical
  owner floor; use an explicit read-only identity and bounded ports. Prove that
  no queue credentials, remote mutation interface or ambient auth is available.
- Verify opt-in/once and stop controls on disposable fixtures first. Preserve
  operator isolation and current queue decision path; keep P3 attribution UNKNOWN.
- To stop a separately approved invocation, disable/remove its caller and retain
  private evidence/floors for review. Keep CI constants false. Revert source hooks
  by an ordinary reviewed PR if required; never edit running automation or delete
  authority history as a rollback. No queue state needs rollback because this
  path has no mutation port.
