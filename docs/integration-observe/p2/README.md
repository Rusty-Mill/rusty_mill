# P2 tested-checkout evidence contract

Home: `docs/integration-observe/p2/README.md` on main after integration.
Tracking: card #1822. Independent of P1A and P1B; based on
`4841b69f68110320d37afc07ce589d6a8dca0ce7`.

This is an inert producer/verifier contract across `pull_request` and
`merge_group`. It uses `ci_plan.py`, the existing `ci.yml` gate dependency list,
`ConnectorArtifactArchives`, and the existing service join. The #2281 evaluator,
#2295 ledger and #2318 adapter still own evaluation, persistence and observation.
No workflow, trigger, uploader, live verifier, permission, secret, queue operation
or Board authorization is introduced. No live observation was performed.

## Producer contract

The evidence archive retains the name `tested-tree`. It contains exactly two
bounded regular files: the unchanged legacy `tested-tree.txt` tree/first-parent
record and `tested-checkout-v1.json`. The existing enabled workflow still uploads
only its legacy file from `plan`; that record alone leaves P2 provenance unknown.
The existing PR artifact and Linux reuse consumer are unchanged.

The JSON schema is `rusty-mill-tested-checkout-v1`. It names the repository and
immutable repository/workflow IDs, workflow path, event, provider head, run ID,
attempt, producer job ID, required gate dependency keys and per-job receipts.
Every receipt has exactly `id`, `key`, `name`, `mode`, `checkout`.

`ci_plan.tested_checkout(cwd)` captures actual clean Git `HEAD`, its tree, and
ordered parents `[tested_base, source_head]`. It rejects dirty/untracked files
and incomplete/non-two-parent history. It does not use `GITHUB_SHA` as execution
proof. A future authenticated producer must capture at each required job's work
boundary; calling this helper in the planning job does not attest later jobs.
`ci_plan.required_job_keys(workflow_text)` reads the existing gate's dependency
keys without running a planner or changing selection. It consumes the complete
literal multiline declaration through the next sibling property or job end;
malformed/unsupported suffixes and duplicate declarations are unavailable.
The verifier must obtain that workflow from the tested tree and authenticate its
plan/matrix expansions.

An `executed` receipt requires a completed successful provider job on this exact
run/attempt and an identical checkout for all executed required work. A
`planned_out` receipt requires a provider skip, null checkout and an authenticated
plan decision. Every required dependency and expanded provider job must be
accounted for. A missing job, partial retry or inherited earlier-attempt result
stays unknown. `reused` work stays unknown in v1: no source proof verifier is
installed. This evidence limitation does not change existing CI reuse behavior.

For PRs, the provider head is the source PR head. The manifest's actual checkout
SHA names the immutable commit to fetch. The current `refs/pull/N/merge` object
may have advanced and is not used as proof of what ran. For merge groups, the
actual tested commit must also equal the immutable group SHA. Both paths verify
the actual Git object's tree and ordered parents.

## Authentication and latest evidence

`GitHubReads(..., producer=ProducerBoundary(verifier))` is privileged application
wiring. There is no production default or input-file option for a live verifier.
The verifier must independently authenticate:

- the exact producer job and every constituent required-work checkout receipt;
- required dependency keys and all plan/matrix decisions in the tested tree;
- workflow/run/event/head/repository and latest applicable attempt;
- immutable archive ID and SHA-256 digest plus the manifest digest.

Only the injected verifier receives a per-call issuance capability. A JSON
`verified` flag, payload attempt number, timestamp, self hash, old capability or
old same-SHA archive cannot establish authentication. This contract deliberately
does not invent a signing protocol or claim GitHub's run-level artifact metadata
provides job/attempt attribution.

The existing reader pins the authorized app/check/workflow, selects the latest
run number without success filtering, joins the exact attempt's gate/check URL
and complete jobs, and downloads via the existing trusted connector port. It
rejects multiple or expired named artifacts, unsafe/duplicate ZIP members,
duplicate JSON keys, incorrect digest and incomplete coverage. Run detail and
latest-run listing are fenced again after archive verification. The existing
adapter checks decision-time gate completion and the existing evaluator decides
eligibility. No second evaluator is introduced.

A later activation decision would need authenticated per-job work-boundary
capture and an aggregate producer at the gate, plus an approved verifier able to
bind the exact upload and constituent receipts. Those hooks are not wired here.
Until then, missing producer/job/attempt facts remain unknown, including attempt
one and any legacy artifact. No real owner receipt or secret is in the fixtures.

## Offline fixtures and checks

`test_integration_services.raw_fixture` creates raw provider-shaped responses and
a deterministic inert archive for each event. `RawProducerVerifier` is confined
to the explicit raw fixture runner; it uses synthetic archive bindings and the
repository gate keys. It is not production authentication. The raw fixture CLI
cannot select a live exchange or verifier. `producer.json` is one synthetic PR
manifest, generated from that fixture, with no credentials or authority grants.

```sh
python3 -m unittest discover -s .github/scripts -p 'test_integration_checkout.py' -v
python3 -m unittest discover -s .github/scripts -p 'test_integration*.py' -v
python3 -m unittest discover -s .github/scripts -p 'test_ci*.py' -v
python3 docs/integration-observe/reproduce_services.py --output /tmp/p2-service-results.json
cmp docs/integration-observe/service-results.json /tmp/p2-service-results.json
```

The controls cover actual clean Git capture; PR/group identity; wrong producer,
workflow, tree and ordered parent; same-SHA prior-attempt archive; full versus
partial retries/inherited jobs; duplicate, expired and unsafe archives; newer
failed/pending runs and advances during verification; missing required work;
unchecked skips/reuse; default unknown and replayed verification capabilities.
Existing replay/shadow fixture outcomes remain unchanged. Real CI producer
execution, upload attribution, production verifier trust, retention, freshness
and deployment readiness are not established by these offline controls.
