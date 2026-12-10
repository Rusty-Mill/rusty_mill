# Fixture-only shadow observation boundary

Home: `docs/integration-shadow/README.md` on `main` after review/integration.
This development slice provides a file-backed observation port and a separate
SQLite shadow ledger. It imports the immutable Phase 1 version 4 evaluator;
there is no second eligibility policy, forge client, credential acquisition,
actuator, webhook, scheduler or deployment. All supplied observations are local
assertions. Reading a file does not authenticate a service identity or grant
permission. Phase 1 fixtures, entry point, receipts and reports remain unchanged.

## Reproduction

From the repository root, Python 3.10+ and the standard library suffice:

```sh
python3 docs/integration-shadow/build_fixtures.py
python3 -m unittest discover -s .github/scripts -p 'test_integration_shadow.py' -v
work=$(mktemp -d)
python3 .github/scripts/integration_shadow.py --input docs/integration-shadow/observations.json --labels docs/integration-shadow/labels.json --db "$work/shadow.db" --at 200 > "$work/at200.json"
python3 .github/scripts/integration_shadow.py --db "$work/shadow.db" --at 201 > "$work/at201.json"
sha256sum -c docs/integration-shadow/SHA256SUMS
sha256sum -c docs/integration-replay/SHA256SUMS
```

The first evaluation has 34 distinct labeled material cases (34 full provenance
snapshots), 16 would-admit controls
(12 would-enqueue, four protected-group finality), 18 blocked, zero label
differences and zero false admissions. The second, with **no new event**, has
34 blocked current decisions, 34 explicitly unlabeled current-time snapshots,
68 accumulated immutable receipts, and the same 16 observational intent markers.
Cumulative labeled material cases remain 34 and cumulative comparisons remain 34;
the unlabeled expiry cycle does not reset that audit. Prior labels apply only to
their exact observation, snapshot, policy, evaluator version, evaluation time and
frozen effective evidence context.
Committed `at200.json` and `at201.json` are complete reproducible CLI output,
including every decision and label comparison. Compare with `cmp` against the
commands above. These synthetic fixture times are explicit integers, not an elapsed live run.
`--at` accepts UTC epoch seconds; the ledger refuses clock rollback.

Replaying the first command at the same time is idempotent. Labels and receipts
are immutable SQL rows; repeating delivery or losing output after commit creates
no duplicate labels, receipts or intent markers. `intents` are deduplicated
observational markers, never pending operations. Always use the `current`
receipts and their evaluation time for present eligibility: an old marker or
positive receipt is not current permission. Distinct protected-group identities
have distinct markers. `would_enqueue` and `would_finalize` are separate stages;
PR checks never substitute for protected merge-group checks.

## Boundary and persistence

`FixtureSource` implements the `ObservationSource` read-only port. An input has
exact fields `version`, `policy`, `observations`; each observation has `id`,
`observed_at`, and a complete Phase 1 `snapshot`. Exact repo, head, tested base,
protected group SHA/first parent, independent review, scoped authorization,
expiry/revocation, dependencies and holds remain explicit. Missing or stale
facts are rejected by the shared evaluator. Missing fields or malformed envelopes
reject the batch rather than fabricating permission. Unknown represented values
remain ineligible. A newer protected group base requires Phase 1's attributable
original intent and explicit base-advance authorization.

One immediate SQLite transaction persists delivery, normalized snapshot,
authenticated-as-asserted CI bindings (including original intent at its original
decision time), immutable labels, receipts and observational markers. A separate
shadow/core version and policy fingerprint prevent silent policy changes or reuse
of a Phase 1/unrelated database. Shadow format version 3 refuses earlier shadow
databases: reproduce into fresh disposable storage; no old receipts are migrated
or rewritten. There is no production schema migration.

Each PR's source revision is monotonic. Lower revisions cannot refresh expiry or
replace a revocation; independently verified CI bindings from late observations
still participate in contradiction detection. Unverified bindings contribute no
authority. Same delivery ID with different content, same revision with different
snapshot (including a superseded revision first encountered late), or a higher revision with older observation time quarantines the PR.
The first accepted full snapshot hash for every PR/revision is immutable and
transactional, including late observations. Rejected deliveries cannot reserve a
revision, register CI bindings, or publish a projection. A conflicting old revision
quarantines the PR while preserving the newer projection. Conflicts are retained
and fail closed across restart. Reused delivery IDs across PRs hold both PRs and
list them in `quarantined_prs`, including a PR with no accepted projection.
A CI run bound to conflicting immutable identities remains contradictory forever
in that disposable ledger. Evaluating all current projections at every explicit
cycle handles expiry even when no new delivery arrives.

The test-only hidden `--crash-at before_commit|after_commit` exits the process
at transaction boundaries. Tests recover using the same command and database,
verify rollback/committed state, and simulate lost acknowledgement. Files must be
local regular JSON files. Duplicate keys, nonfinite JSON, unexpected fields,
future evidence and wrong repositories are rejected. There are no URL, token,
service, dispatch, label-write or permission options.

## Fixture coverage and labels

`build_fixtures.py` builds observations from immutable Phase 1 synthetic controls.
It authors expected booleans independently of predictions and operation outcomes,
then freezes context through the canonical provenance path (which checks original
intent eligibility at its original decision time). `labels.json` contains
observation/snapshot/policy hashes, the canonical evaluator version,
evaluation/capture times, the frozen `evidence_context`,
fixture author, rationale and `outcome_seen: false`; normal CI needs no private inputs. These are authored synthetic expectations, **not independent real-run
labels** and not evidence of operational benefit.

Positive controls: PR fixture IDs 1–12 complete pre-enqueue; 13–14 complete
same-base finality; 15–16 explicitly authorized newer-base finality.
Every negative fixture, in order (IDs 17–34): revoked review, revoked authorization,
stale review head, expired authorization, wrong CI repository, workflow, check,
event, head, base, unknown holds, owner hold, changed dependency, missing CI,
unknown head, conflicted PR, missing original intent, missing base-advance approval.
Additional disposable tests cover duplicate/conflicting delivery and revision,
cross-PR ID reuse, late delivery after revocation, late CI contradictions,
unverified CI unable to poison a binding, embedded original provenance persistence,
crash/restart before and after commit, lost acknowledgement, expiry without events,
simulated six-day time advance, clock rollback, immutable rows/labels, foreign DB
refusal and fixture reproduction/Phase 1 checksum preservation. Review regressions
cover old-revision contradictions first seen before or after the latest revision,
30 repeated CLI polls across restart, reordered finality checks and two satisfied
dependencies counting one case across restart, changed prerequisite/check controls
(including changes that keep every gate green),
hold/blocker reordering, effective expiry/hold case changes, review and authorization
changes while blocked, and stale labels after an observation refresh or changes to
CI/quarantine. Unrelated CI leaves the label context intact.
An isolated audit test deliberately pairs the positive control with a blocked
label, then proves the discrepancy survives restart and later clean/unlabeled
polls. This injected disagreement is separate from the zero-discrepancy corpus.

## Frozen context, material cases and cumulative audit

A full `snapshot_hash` preserves every source revision and evidence timestamp.
The `observation_hash` additionally commits the original delivery ID and observation
time. An equivalent delivery leaves the original source reference intact. A
higher accepted revision has a new source reference even if its material key matches.
Each receipt additionally freezes `evidence_context` and its `context_hash`: the
persisted run bindings actually consulted by canonical provenance/evaluation,
including original-intent bindings at their original decision time, plus the PR's
quarantine holds. An absent run binding is explicit; an immutable run contradiction
is `[]`. Unverified references and unrelated runs do not acquire authority or
change this context. The observation, snapshot, policy, evaluator version and
evaluation time complete the receipt's inputs. A new label must match a current
receipt exactly. A previously accepted label for the same observation and time with
a changed context leaves the current receipt unlabeled and produces a context-mismatch
audit record. Each comparison records the exact receipt ID and label hash. Old
labels and receipts stay unchanged. Freeze context before any prediction or
outcome inspection; `freeze_context(snapshot, policy, at, runs, holds)` exposes this
pure preparation step without choosing an expected admission result.

The durable `labeled_cases` ledger counts material cases, not polling activity.
`case_key` retains policy, exact candidate/group identity, principals, review and
authorization assertions, evidence origin/source/scope, CI provenance, dependencies,
holds, frozen durable context and canonical decision. Its counting projection
omits source revision (also embedded intent revision), delivery ID and raw clock
values. Evidence clocks become their effective `current` facts using the shared
Phase 1 Evidence type; original intent uses its original decision time. A new
clock/revision with unchanged effective facts creates no new case. An effective
hold, expiry or other material change does. All full provenance hashes remain
available in the receipt/snapshot ledger. The counting projection sorts only the snapshot-level `holds`, `blockers`,
`dependencies` and `checks` collections (including embedded original intent),
preserving multiplicity and every item's facts. Reordered polls share a material
case; changed prerequisite/check facts stay distinct. Stored snapshots, labels
and full provenance hashes retain exact input order. `Identity.parents` and all
parent arrays in evidence scopes remain ordered and unchanged. This projection
only counts cases; it never decides admission or relaxes the canonical evaluator.

Output separates `current_*` figures from `cumulative_*` audit figures:

- `current_labeled_snapshots` is this cycle's paired receipt count;
  `current_labeled_cases` deduplicates their material keys. `current_unlabeled`
  includes missing and context-inapplicable labels. Current comparisons,
  differences, false admissions and context mismatches describe this cycle only.
- `cumulative_labeled_cases` counts material keys ever paired with a matching
  frozen label; `cumulative_comparisons` counts immutable paired receipt IDs.
  Thirty repeat polls can produce 30 provenance receipts and comparisons but one
  labeled material case. Label disagreements still count as labeled cases and
  independently fail the zero-discrepancy acceptance criterion.
- `cumulative_differences` retains every disagreeing comparison with its original
  receipt ID, snapshot/context/case hashes and evaluation time. Cumulative false
  admissions count comparisons; `cumulative_false_admission_cases` separately
  counts affected material cases. Cumulative context mismatches retain excluded
  contexts and original receipt IDs. A later clean or unlabeled cycle never
  clears earlier discrepancies.

Bindings, labels, comparisons, context-mismatch records, case keys, receipts and
intent markers commit atomically. Restart and lost acknowledgement neither erase
audit history nor duplicate cases/comparisons. Receipt, label, revision-binding
and audit rows reject SQL update/delete. Only an exact matching-context label can
create a comparison; a context mismatch never becomes an assumed blocked label.

## Future read-only shadow criteria — not authorization

No live observation run occurred. A coordinator must separately authorize its
repository, exact start/end (at most seven days), read-only evidence access and
stop conditions. There is no live adapter in this PR. Before such a run, an
independent labeler must capture at least 30 cumulatively distinct material cases,
with full candidate snapshots and
exact immutable source head/base, stage, scoped permission and prerequisite state,
evidence origins and evaluation time, before inspecting actual enqueue/merge
outcomes or controller predictions. Freeze hashes and labels first. Keep unknowns
explicit; historical operations are not admission truth. A label without trusted
gates is blocked, never repaired using outcomes.

Measure every full snapshot and material-case denominator, current and cumulative
unexplained would-admit differences,
false admissions, missing provenance and all excluded/unlabeled rows. Require zero
false admissions and no unexplained would-admit differences; reconcile every
conflict. Test process restart during that separately authorized bounded run,
re-evaluate expiry without an event, and preserve old receipts. Synthetic restart
coverage here does not satisfy that elapsed-run criterion. Stop for unexpected
writes, permission requirements or evidence contradictions. Any subsequent live
observation, controller writes, automated enqueue or rollout needs another
explicit go/no-go. No throughput or controller-effort gain is established here.
