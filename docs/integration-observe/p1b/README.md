# P1B private owner authority — implementation only

Home: `docs/integration-observe/p1b/README.md` on main after integration.
Tracking: Mill Board #1821, independent P1B work order. Base:
`4841b69f68110320d37afc07ce589d6a8dca0ce7` (P1A landed). This slice does not
close the card. Independent review and ordinary required CI must cover the
published exact head. No Board access, observation, activation or queue action
is performed by this change.

## Private lifecycle

`crates/apps/rusty_mill_board/src/owner_authority.rs` is a private, unregistered
library model. Nothing calls it in production. There is no public Rust API,
MCP tool, HTTP route, CLI, schema migration, credential discovery or key setup.
The module deliberately permits dead code while its activation is absent.
`api::Identity` is the existing transport-authenticated Board identity, not
actor/role fields supplied by a gesture. Application trust setup pins its complete
human owner identity, audience, immutable repository id/name and policy revision.
A generic Admin, agent identity, connector or another principal cannot substitute
for that identity. Existing Wheelhouse UI and BBP approvals are not inputs.

A gesture names its UUID, owner, audience, policy revision, epoch, displayed
sequence, exact operation, coverage, change, predecessor version and explicit
display/expiry times. The operation has the existing evaluator's stage, repository,
PR, full head/base and exact ordered merge-group identity/parents. A different
head, tested base, group or group base is another operation. No wildcard scope is
accepted. The independently supplied trusted readback must match the submitted
operation and coverage exactly. Coverage retains Board card UUID/revision and
hashes of the current timeline, reviews and threads. P1A declarations and holds
remain separate Board facts; a private grant cannot erase them.

`Allow` creates one operation's first incarnation. `Revoke` names the exact latest
allow/regrant version. `Regrant` names its exact latest revocation. All append to
one global monotonic sequence. Stale displayed sequence, conflicting reuse of a
gesture UUID, invalid transition and replay of an old grant or revocation are
refused. Exact duplicate delivery of the latest committed gesture returns its
same signed receipt without appending. It must still pass principal, scope,
freshness and expiry checks. A duplicate cannot restore revoked authority.

The direct path requires the pinned Board identity. The narrow private
`TrustedIntegration` trait can authenticate and convey one identity/gesture pair.
It receives no signing key, journal handle or issuance capability; its result goes
through the same direct path and commit. There is no integration implementation,
chat importer, secondary authority store or public transport. A JSON assertion
cannot install a trusted integration.

## Receipt and persistence contract

The model receives an **already configured** `rusty_pk::ed25519::SigningKey`.
It never calls `load_or_create`, generates or rotates a key, or changes permissions
or credentials. Tests use the existing Board receipt convention's disposable
fixed test seed, never a real owner receipt or secret. BBP receipt bytes/protocol
are unchanged. The signed private record includes version, pinned policy,
sequence, commit time, previous signature and the entire gesture. Both each record
and the enclosing canonical state are authenticated using the existing Ed25519
primitive. Deserialization rejects unknown journal/gesture fields; no receipt is
handed out until persistence succeeds.

The existing Board `identities::read_private` and `rusty_atomic_file::write_private`
patterns keep this journal private and commit it by fsync/atomic replacement.
This is a private authority journal, not another eligibility/decision ledger.
The Card `Store` trait and P1A Card schema are untouched. An exclusive create-new
sibling lock prevents competing instances; the CAS compares displayed sequence
under that lifetime lock. The same path must be the one configured canonical
journal. Initial creation is explicit and refuses an existing file; opening a
missing journal never silently creates empty authority. A trusted private parent
directory/ACL is a deployment prerequisite, not configured here.

Every read verifies the full signature chain, sequence, unique gesture ids,
transitions, policy, epoch and retained prefix floor. A `Floor` carries epoch,
sequence, last receipt signature and observed time. A caller must retain it
independently for restart/restore detection. An older restore or conflicting
prefix is refused. Time cannot go backwards within the model or across a restart
with that floor; an expired grant cannot revive after such a rollback. A new
policy revision/epoch or signing key cannot silently reinterpret old state.
The model does not implement epoch changes, migration or rotation. Loss of both
canonical state and every independent floor/time anchor is not detectable by a
new process and provides no recovery assurance.

At most 128 records and one MiB are retained; history is never truncated. At the
record cap, reads cannot claim complete effective coverage and additional gestures
are refused. A failed write returns no receipt and poisons that instance, even
when replacement may already have happened before directory fsync failed.
Reopening authenticates persisted state; redelivery reconciles the same gesture
without duplication. A crash can leave the lock behind: the model fails closed
and never removes another instance's lock or supplies automated recovery. All
such operational recovery remains outside this implementation.

## Existing adapter, evaluator and ledger

`.github/scripts/integration_owner_authority.py` contains a private
`_CanonicalAuthority` verifier binding for the existing #2318 `AuthorityBoundary`.
There is no installed production connection between Python and Rust. Its injected
port must be a privileged, authenticated **current canonical lifecycle read**,
with the retained durable floor; it is not a reader of standalone signed bearer
receipts. A port is application trust setup, never selectable by a fixture or
input file. Rust authenticates the journal/owner; the Python binding validates
that authenticated projection against the immutable `AuthorityRequest`, pinned
owner/audience/policy/epoch/repository id, sequence/effective version, complete
coverage, action and freshness. Only the existing boundary's local verifier
capability issues adapter evidence. Each capture/fence reads current state anew.
Missing, malformed, expired, revoked, regressing, conflicting or incomplete state
fails closed. In-memory Python floors supplement the port's durable floor; they
do not replace it. Cross-process transport authentication is not implemented.

`snapshot.json` is a synthetic projection, checked against the actual Rust model
result. It contains no signature, credential or real owner receipt and is never
production authority. The Unix-only test bridge feeds the actual model result
through the Python binding, raw fake GitHub/Board readers, #2318 adapter, #2281
evaluator and #2295 ledger. All Rust lifecycle assertions also run on Windows;
only that Python subprocess bridge is Unix-only because the existing adapter
uses POSIX `fcntl`. CI's existing Ubuntu plan-tests independently discovers the
Python tests. No workflow or CI file changes.

The projection supplies current exact-op authorization only. It does not mint an
independent review, original pre-enqueue decision/intent or newer-base advance
attestation; those fields remain null. The existing evaluator/ledger still own
those separate requirements. Tests validate exact finality/newer-base scope at
the lifecycle boundary, but **do not claim finality admission** without the earlier
required evidence. One synthetic pre-enqueue positive reaches the existing
would-admit decision; it establishes no deployment or live authorization.

## Reproduce and evidence limits

From the repository root with its pinned Rust toolchain and Python standard library:

```sh
cargo test -p rusty_mill_board --lib
cargo test -p rusty_mill_board
cargo clippy -p rusty_mill_board --all-targets -- -D warnings
cargo fmt -p rusty_mill_board --check
python3 -m unittest discover -s .github/scripts -p 'test_integration*.py' -q
python3 docs/integration-observe/reproduce.py --output /tmp/p1b-normalized.json
cmp docs/integration-observe/results.json /tmp/p1b-normalized.json
python3 docs/integration-observe/reproduce_services.py --output /tmp/p1b-services.json
cmp docs/integration-observe/service-results.json /tmp/p1b-services.json
sha256sum -c docs/integration-replay/SHA256SUMS
sha256sum -c docs/integration-shadow/SHA256SUMS
sha256sum -c docs/integration-observe/SHA256SUMS
sha256sum -c docs/integration-observe/p0/SHA256SUMS
python3 .github/scripts/changes.py check
```

The original fixture/report files, source manifests, P1A files and earlier
checksums are unchanged. The test inventory covers direct and conveyed gestures,
wrong principal/audience, generic Admin/agent/connector, stale display/head/base,
coverage changes, duplicate/conflicting gestures, revoke/regrant replay, expiry,
clock rollback, failed/uncertain commits, missing/competing journals, restore,
restart, epoch/policy/key mismatch, tampering and saturation. Python also checks
raw assertions cannot install the verifier, authority changes/revocation during
capture, and expiration through the existing ledger. Local fixture results are
not independent review, required CI, live private authentication, production
filesystem durability, deployment readiness or observed operational benefit.

Local validation on Linux: all 443 Board library tests passed (including ten P1B
model tests and the actual Rust-to-Python bridge). All 120 Python integration
tests passed. All 36 Board integration targets other than `backup_script` passed
(416 tests, five existing live tests ignored); the binary test and doc-test target
also passed. The full crate command stopped at the existing backup target:
6 passed and 11 failed because `rsync` is absent. The image also lacks the
supported system-package helper; no host setup was changed. Clippy with warnings
denied, formatting and change-fragment validation passed. Both observation
reports reproduced byte-for-byte and all four pre-existing checksum inventories
passed. The P1B inventory is independently reproducible with
`sha256sum -c docs/integration-observe/p1b/SHA256SUMS`. These local results do not
establish Windows execution, hosted required CI or independent review.
