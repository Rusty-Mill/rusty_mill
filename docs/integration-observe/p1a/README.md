# P1A Board source model — implementation only

Home: `docs/integration-observe/p1a/README.md` on main after integration.
Tracking: Mill Board #1820, P1A only. Scope: coordinator's December 15, 2026 work
order. Initial main and overlap check: `502933c9a`; open PR searches for P1A,
1820, Board and declaration found no matching implementation. Board itself was
not accessed. This source change does not close the card or authorize observation.

## Proposed schema and API, for source review only

Owner for the Card/store/API contract: Mill Board, reviewed by `dottiusmaximus`.
Owner for normalization: the existing #2318 observation adapter boundary. Both
changes live in this source PR. Independent review and required CI on its exact
head remain gates; the coordinator owns their verification and any later activation.

- Add optional `Card.pr_source: Source` (default absent, omitted when absent).
  `Source` is `{source: "mill-board-pr-v1", history: [Record]}` in the existing
  card JSON. There is no SQL table, SQL schema-version change or live migration.
  Old cards remain undeclared, including cards already Done or closed.
- A `Declare` records `Candidate {pull: {repository, repository_id, pr, pr_id},
  head, target: "main", base: null | full_sha}`, explicit `coverage: [card_id]`
  and complete `dependencies: [{card, pull, head}]`. Base is populated only when
  the declaration is base-scoped. All SHAs are full lowercase 40-digit values.
  Dependencies must annotate exactly the existing `Card.deps`, without adding
  edges. Card and dependency project/repository checks use the existing registry.
- This smallest bounded model supports **one authoritative source card per PR**.
  Coverage must be explicitly the singleton source card; a multi-card declaration
  is rejected, never described as complete. Each source card owns one immutable
  PR identity across all heads. MemStore/SQLite refuse competing source ownership
  in the same card commit, including conflicting repository id/name spellings.
  Cross-repository dependencies and multi-card aggregation are unsupported and
  fail closed. Extending that contract requires separate source review.
- `Place {head: null | full_sha, reason}` and `Release {placement: UUID}` append
  immutable operations. Every record retains operation UUID, mandatory `if_rev`,
  authenticated actor, commit time and committed card revision. A release names
  an exact placement incarnation. An old release cannot release a later hold;
  duplicate identical delivery is idempotent, conflicting delivery is rejected.
  New declarations retain prior hold history. PR-wide holds survive head changes;
  a prior head's declaration never supplies clearance for a new head.
- `api::pr_source_model` is an **unregistered library model entry point**. It
  requires an injected transport-bound `Identity`; writes reuse existing actor,
  connector registration, Triage and project checks. Arguments contain card id,
  revision, exact candidate, optional update and existing actor fields. There is
  no new MCP tool, HTTP path, CLI command, service caller or permission grant.
  Read results contain source, card id/revision, coverage, complete, exact
  candidate, dependencies, active hold placement ids and complete history.
  Unknown source, incomplete history, wrong identity/head/base and stale revision
  are errors. Both histories and dependency annotations are bounded at 128;
  a full log remains valid stored history but reports `complete: false`, so it
  cannot establish clearance. Further appends are refused without changing stored
  state; history is never truncated. History can grow only by appending.

The model requires a store that explicitly promises atomic source/card/event
commits. MemStore and the existing SQLite transaction opt in. The retired Tick
adapter does not; it cannot read or write authoritative P1A evidence. SQLite
ownership validation runs within its existing immediate transaction and revision
CAS, not under a separate authority lock. Generic card edits cannot erase or
rewrite source history. An ordinary dependency-edge change makes the prior
projection incomplete until another complete declaration is appended.

## Existing adapter, evaluator and ledger

`MillBoardReads` accepts an optional explicitly injected projection reader. There
is no production binding. It reads existing authenticated `card_get(history=all)`
and compares the projection's full history, card id, revision and explicit
coverage to that card. It validates source vocabulary, exact raw provider PR and
repository identity, current head, optional base, edge coverage and hold
incarnations before mapping facts. The PR id comes from the existing raw PR read.
Absent projection injection preserves the previous unknown Board joins exactly.
A file cannot install a private verifier or a production projection client.

Typed dependency identity/head flows into the **existing** #2318 dependency
reader and immutable merge/ancestry checks. The added native PR id/head guard is
at that boundary. Done/closed card state never supplies merge evidence. Nothing
adds GitHub requests, an ancestry implementation, another dependency graph, an
eligibility evaluator or a reporting path. #2281 remains the evaluator and #2295
remains the ledger with its revision floors, decisions and reports. Owner grants,
CI receipts and queue correlation remain outside P1A. Complete Board evidence
alone still cannot authorize admission.

`integration_service_fixture.py` can inject only raw disposable projections from
`board_projections`; it still constructs fake exchanges. No production exchange,
credentials, installed service, live Board or GitHub mutation is used. The shared
`source.json` is checked against the actual Rust authenticated model result and
consumed by Python adapter tests, preventing silent schema drift between them.

## Reproduce and limits

From the repo root, using the pinned toolchain and Python standard library:

```sh
cargo test -p rusty_mill_board
cargo clippy -p rusty_mill_board --all-targets -- -D warnings
cargo fmt -p rusty_mill_board --check
python3 -m unittest discover -s .github/scripts -p 'test_integration*.py' -q
python3 docs/integration-observe/reproduce.py --output /tmp/p1a-normalized.json
cmp docs/integration-observe/results.json /tmp/p1a-normalized.json
python3 docs/integration-observe/reproduce_services.py --output /tmp/p1a-services.json
cmp docs/integration-observe/service-results.json /tmp/p1a-services.json
sha256sum -c docs/integration-replay/SHA256SUMS
sha256sum -c docs/integration-shadow/SHA256SUMS
sha256sum -c docs/integration-observe/SHA256SUMS
sha256sum -c docs/integration-observe/p0/SHA256SUMS
python3 .github/scripts/changes.py check
```

Rust tests exercise the authenticated model entry on disposable SQLite files,
including concurrent independent connections, failed event-transaction rollback,
idempotent duplicates, immutable hold history, release/place ABA, PR-wide and
head-specific scope, explicit-empty round-trip, exact identity and base guards,
legacy cards, unknown/truncated source, dependency edge changes, restart and an
older restored checkpoint. Python tests exercise the existing raw fixture CLI and
ledger, including required dependency head/id changes, missing merge, ancestry
failure and projection/end-fence disagreement. Existing tests cover applicable
base/ordered parent binding. The prior normalized and raw reports are reproduced
without new evidence; their fixture/report files and checksums are not changed. The existing source
manifest updates only the four adapter/fixture source digests changed by P1A.

A restore is safe only relative to a retained revision floor/history. An older
checkpoint cannot satisfy a later requested revision; the adapter's existing
ledger also preserves observed floors. Loss of both Board and all independent
floors/history cannot be detected by a fresh process and supplies no clearance
claim. No live interface, deployment behavior, production restore procedure,
production schema migration, observation run or queue action was verified.
No merge or later slice is authorized here.

Local validation for this source change: six P1A Rust integration tests and 111
Python integration tests passed. All Board library/binary/integration targets
other than `backup_script` passed; the five existing live tests stayed ignored.
The full crate command stopped in `backup_script`: 11 of its 17 tests failed
because `rsync` is absent from this image. The supported system-package helper
is also absent, so no system setup or repository dependency was changed.
Clippy with warnings denied, formatting, change fragments and existing checksum
inventories passed. Both existing observation reports reproduced byte-for-byte.
These are local fixture results, not required CI or an independent approval.


## Review corrections at the existing source branch

The requested corrections in [review comment 7736613301](https://github.com/Rusty-Mill/rusty_mill/pull/2407#issuecomment-7736613301)
keep the same Card JSON and projection fields. At exactly 128 valid records the
projection is incomplete for clearance, while all 128 records remain valid and
immutable. The adapter independently refuses saturated history even if a caller
contradicts it with `complete: true`. The disposable Board-to-adapter regression
fills the cap with distinct authenticated operations, refuses a new hold, checks
that the stored card and projection are unchanged, and passes that actual result
through the raw fixture CLI and existing evaluator/ledger; neither completeness
claim can produce a would-admit result. This does not lower the storage cutoff.

A mutation response now projects the exact Card returned by the successful CAS,
without another store read. That snapshot's immutable history binds the requested
operation id to its committed revision; it is an acknowledgment at that revision,
not a claim that it remains the latest card. A deterministic store fixture lands
an ordinary edit immediately after the source commit and before returning it to
the wrapper. The response still acknowledges source revision 1, while current
storage is revision 2. Re-delivery of the original operation id reconciles against
the newer snapshot without another write or history entry. Current-state reads
continue to require the exact requested revision. No response shape changes.

Correction validation: all eight P1A Rust integration tests (including the
Board-to-adapter saturated-state CLI regression and deterministic commit/read race)
passed, as did the 433 Board library tests, 111 Python integration tests, clippy
with warnings denied, formatting, change-fragment and checksum checks. Both prior
observation reports reproduced byte-for-byte. Prior-head CI is not evidence for
this correction; the new head needs fresh required CI and exact-head review.


## Windows test boundary

The offline adapter uses POSIX `fcntl` locking. The saturated-history Rust test
keeps all 128 authenticated operations, saturation, refused-hold and unchanged
stored-state/projection assertions on both Unix and Windows. Only its actual
Board-result-to-Python subprocess bridge is `cfg(unix)`. That bridge continues to
exercise the real disposable Board result through the existing CLI on Unix.

The equivalent Python saturated-state CLI regression is independently discovered
by `.github/workflows/ci.yml` job `plan-tests` (`plan script unit tests`), which runs
on Ubuntu and executes `unittest discover -s .github/scripts -p 'test_*.py'`.
It supplies distinct valid operations through the cap and verifies the existing
adapter/evaluator/ledger blocks both incomplete and contradictory complete claims.
No CI workflow, protection, adapter platform contract or dependency changed.
Windows execution must be verified by fresh required CI; local checks run on Linux.

Local Windows-fix validation on Linux: all eight P1A Rust tests and 112 Python
integration tests passed, along with clippy (warnings denied), formatting and
change-fragment checks. `plan-tests` is included in `required-gate`'s existing
needs list. No Windows runner was available locally; its result remains a fresh
CI gate for the corrected head.
