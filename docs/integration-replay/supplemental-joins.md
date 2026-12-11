# Local supplemental observations and coverage joins

Home: `docs/integration-replay/supplemental-joins.md` on `main` after integration.
The public-only window evidence remains independent of private supplements;
replay schema 3 records explicit stages. Supplemental owner observations
are optional local files outside the checkout, not public fixtures or live
permissions. The CLI accepts only minimized metadata: repository, PR, observed
approval time, recorded enqueue time and public enqueue event URL. Do not include
private chat IDs/text, account recovery details, credentials or raw audit notes.

```json
{"version":1,"observations":[
  {"repo":"Example/repository","pr":1,
   "observed_at":"2026-01-01T10:00:00+00:00",
   "enqueue_at":"2026-01-01T10:01:00Z",
   "event_url":"https://github.com/Example/repository/pull/1#event-123"}
]}
```

Supply a separate local `public-joins.json` with version 1, repository and `prs`.
Each PR row carries `pr`, `current_author`, `timeline`, `reviews`, `groups`.
A timeline row has public `id`, `event`, `created_at`, `head_sha`. A review has
`actor`, `state`, `commit`, `submitted_at`, `source`. A group has `run_id`,
`attempt`, `head` (immutable group SHA), ordered `parents`, `created_at`,
`workflow`, `event`, and `gates` (name, conclusion, start/completion times).
Other collected current PR fields are context only; current head/draft/base
cannot replace a historical snapshot. The synthetic tests construct the minimal
shape, and assert that default replay needs neither supplemental file.

Run the existing entry point, writing its potentially private output outside Git:

```sh
scratch=$(mktemp -d)
python3 .github/scripts/integration_replay.py \
  docs/integration-replay/results/pilot-input.json \
  --db "$scratch/supplement.db" \
  --owner-observations /absolute/private/owner-observations.json \
  --public-joins /absolute/private/public-joins.json \
  > /absolute/private/supplement-replay-output.json
python3 -m unittest discover -s .github/scripts -p 'test_integration_replay*.py' -v
```

The join requires exactly one public event with matching repository, PR, timestamp
and event ID, plus exactly one historical enqueue row. Duplicates, ambiguous or
missing joins reject the supplemental replay. An observation attaches only to
that row, never all enqueues/heads of the PR. Unbound approval evidence records
an observed value with a partial scope and unknown validity; it supplies no
issuer trust, reviewed head/base, expiry or revocation interval. Pre-enqueue
observations do not need a future group identity or group CI; those belong only
to queued finality. Existing
independently scoped authorization is preserved. The same evaluator computes
eligibility before/after; the supplemental output includes both admission totals,
observation-presence coverage, original input hash, explicit stage, candidate public groups (finality context) and
per-row remaining evaluator reasons. It does not hardcode an admission result.

Group SHA/parent facts are public candidate identities, separate from an exact
enqueue binding. A temporal neighbor, mutable queue ref, successful later run,
commented review, or historical enqueue cannot bind an owner's approval to a
reviewed head. For #2255, different reviewed parents and immutable groups stay
different even though both runs have attempt 1 and the same queue ref. The first
enqueue observation cannot populate the second enqueue's authorization.

Reproducible join and coverage plan for unavailable evidence:

| Gate | Read-only collection and exact join | Fail-closed gap |
| --- | --- | --- |
| Enqueue | All pages of `GET /repos/{repo}/issues/{pr}/timeline?per_page=100`; match `added_to_merge_queue` event ID and UTC time to the supplied public URL. | A null historical head remains null. Time ordering cannot manufacture the missing immutable binding. |
| Original intent link (finality only) | Retain the pre-enqueue snapshot, exact original CI-tested base, decision time/key and an attributable link receipt. Match source head/repository/PR/base, re-evaluate the original at its decision time, and separately verify actual group first parent and check bases. | No derived group-parent key substitutes for the original intent. If the parent advanced, require current explicit owner/policy `base_advance` permission or hold for refreshed authority. |
| Candidate group (finality only) | All pages of `GET /repos/{repo}/actions/workflows/ci.yml/runs?event=merge_group&created={start}..{end}&per_page=100`; fetch each relevant immutable run and `GET /repos/{repo}/git/commits/{group_sha}`. Retain repo/workflow/event/run/attempt/group/ordered parents/creation time. | Queue ref alone cannot choose the group; retain all candidates. Need independent historical enqueue/head/group receipt or audit artifact to prove the binding. |
| Owner decision | Locally supplied trusted audit attestation naming issuer, exact repository/PR/reviewed head/base and intended integration scope, observed/validity times, revocation state and evidence reference. Keep original notes private. | The minimized observation has no immutable head or validity/revocation scope. Do not infer it from "last gate" wording or a later outcome. |
| Independent review | All pages of `GET /repos/{repo}/pulls/{pr}/reviews`, plus review-dismissal/force-push timeline events. Join review ID, actor, reviewed commit, effective state and submitted time to the exact candidate head at decision time. Resolve trusted actor identities and independence from author/controller using independently attributable evidence. | `COMMENTED`, self-review, current state alone, or unbound private recollection cannot become an independently attributable approval. A separate reviewed-head audit may be needed when the policy uses non-formal review. |
| PR required CI | Fetch `ci.yml` runs for the exact independently bound head and event `pull_request`; paginate run jobs and `GET /repos/{repo}/commits/{checked_sha}/check-runs`. Verify workflow path/identity, check name, app, repository, PR source head/merge-test parents, base, run/attempt and completed success by the decision time. Retain missing/expired artifacts as gaps. | Do not equate a current branch check, another workflow/app, later success or a merge-test SHA with an unproven source head. |
| Protected group CI (finality only) | Same run/jobs/check-run join on the immutable group SHA and ordered base/reviewed parents, event `merge_group`, correct app/workflow/check, and completed success by decision time. | A group created/tested after enqueue cannot provide green evidence at the enqueue instant. More collection cannot move a later gate backward in time. This is required only at queued finality. It is not a missing pre-enqueue gate; pre-enqueue requires current-head PR CI and all common gates. |
| Dependencies | Historical owner-approved dependency declarations at the decision point, with exact required heads and attributable merged/satisfied receipts before that point. Bind the declaration revision and each dependency to the candidate scope. | Unknown dependency declarations are not an empty dependency set; a changed dependency invalidates earlier satisfaction. |
| Holds / PR state | Historical owner hold/blocker registry plus PR draft/open/close/reopen, label and conflict evidence at the same scope/time. Use immutable base/head conflict computation or an attributable historical result. | Current mergeability/draft/labels and a later merge do not prove no historical hold/blocker/conflict. |

Preserve source endpoint, query bounds, pagination completeness, retrieval time,
normalized file hash and every immutable identity. Separate observed public facts,
locally supplied owner decisions, inferred candidate relationships and unknowns.
For each additional scoped fact, replace only its corresponding snapshot field,
then rerun the unchanged evaluator and compare the original denominators, admission
totals, discrepancy classification and remaining reasons. A defect is an unexpected
result against independently supplied policy truth, never mere disagreement with
a historical enqueue. Established denials require the same trusted issuer,
independence, allowed origin, exact scope and current evidence checks as approvals;
untrusted denial claims remain missing provenance. Normal CI runs public and synthetic inputs only. No live
adapter, permission change, deployment or Phase 2 is authorized by this procedure.
