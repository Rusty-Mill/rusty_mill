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

The first evaluation has 34 distinct labeled snapshots, 16 would-admit controls
(12 would-enqueue, four protected-group finality), 18 blocked, zero label
differences and zero false admissions. The second, with **no new event**, has
34 blocked current decisions, 34 explicitly unlabeled current-time snapshots,
68 accumulated immutable receipts, and the same 16 observational intent markers.
Prior labels apply only to their exact snapshot, policy and evaluation time.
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
of a Phase 1/unrelated database. There is no production schema migration.

Each PR's source revision is monotonic. Lower revisions cannot refresh expiry or
replace a revocation; independently verified CI bindings from late observations
still participate in contradiction detection. Unverified bindings contribute no
authority. Same delivery ID with different content, same revision with different
snapshot, or a higher revision with older observation time quarantines the PR.
Conflicts are retained and fail closed across restart; this slice has no automatic
quarantine clearing. Reused delivery IDs across PRs hold and report both PRs.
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
It authors expected labels without invoking the evaluator or examining operation
outcomes. `labels.json` contains snapshot/policy hashes, evaluation/capture times,
fixture author, rationale and `outcome_seen: false`; normal CI needs no private
inputs. These are authored synthetic expectations, **not independent real-run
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
refusal and fixture reproduction/Phase 1 checksum preservation.

## Future read-only shadow criteria — not authorization

No live observation run occurred. A coordinator must separately authorize its
repository, exact start/end (at most seven days), read-only evidence access and
stop conditions. There is no live adapter in this PR. Before such a run, an
independent labeler must capture at least 30 distinct candidate snapshots with
exact immutable source head/base, stage, scoped permission and prerequisite state,
evidence origins and evaluation time, before inspecting actual enqueue/merge
outcomes or controller predictions. Freeze hashes and labels first. Keep unknowns
explicit; historical operations are not admission truth. A label without trusted
gates is blocked, never repaired using outcomes.

Measure every labeled snapshot, denominators, unexplained would-admit differences,
false admissions, missing provenance and all excluded/unlabeled rows. Require zero
false admissions and no unexplained would-admit differences; reconcile every
conflict. Test process restart during that separately authorized bounded run,
re-evaluate expiry without an event, and preserve old receipts. Synthetic restart
coverage here does not satisfy that elapsed-run criterion. Stop for unexpected
writes, permission requirements or evidence contradictions. Any subsequent live
observation, controller writes, automated enqueue or rollout needs another
explicit go/no-go. No throughput or controller-effort gain is established here.
