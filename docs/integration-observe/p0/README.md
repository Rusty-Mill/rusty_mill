# P0 queue correlation: UNKNOWN on the current route

Home: this directory on main after integration. Tracking: card #1815 (unchanged).
Scope authority: coordinator's P0 work order; qualification/v0.2 details beyond
that supplied work order were not independently available here. No Board access,
source merge, observation, writer, mutation or later slice is authorized by this PR.

Base: `ce67477691cddc056e215d0b24a5e3b981809720`. Collection:
2026-12-14 21:45 UTC, authorized existing GitHub read connector, one historical
sample #2387. Both runs identify repository ID `1347460591` and workflow ID
`343040942`. Runtime versions remain evaluator 4, shadow 3, adapter 2. Open-PR search for P0/correlation/1815 and local branch history found
no competing implementation. No second sample needed: another matching head
would not repair the absent action receipt/native entry identity.

## Observed evidence and permission matrix

Only small public provider fields are retained below. No private PR body, owner
text, credentials, signed URLs or unrelated account data are copied.

| Source (read only) | Observed public facts | Coverage / unavailable join |
| --- | --- | --- |
| [PR #2387](https://github.com/Rusty-Mill/rusty_mill/pull/2387) REST | source `5ae422274ca119073bb1a838274bbe9537e94e3c`, merged commit `98c12b74a1701a8484c9201de2b6aee5a4a0509d` | Later merge outcome is not admission authority |
| [Timeline](https://api.github.com/repos/Rusty-Mill/rusty_mill/issues/2387/timeline?per_page=100) | add event 39344299182 at 19:15:08Z by dottiusmaximus; merge 39345632613; removal 39345632988 at 19:27:38Z | add/removal commit_id null; no native entry ID or action receipt. UI confirmation not independently captured |
| [PR run 49367070751](https://github.com/Rusty-Mill/rusty_mill/actions/runs/49367070751) | pull_request, attempt 1, `.github/workflows/ci.yml`, source head above, success; created 19:00:10Z | No queue entry or original intent; pull_requests array empty |
| [Group run 49370275100](https://github.com/Rusty-Mill/rusty_mill/actions/runs/49370275100) | merge_group, attempt 1, same workflow, head `98c12b74a1701a8484c9201de2b6aee5a4a0509d`, success; created 19:15:28Z | Mutable queue branch name only corroborates; pull_requests array empty |
| [Group commit](https://api.github.com/repos/Rusty-Mill/rusty_mill/git/commits/98c12b74a1701a8484c9201de2b6aee5a4a0509d) | ordered parents `7c1976568e6941cc27ac699f399da0f3d4b30fcf`, source head above | Immutable topology observed; entry-to-group edge absent |
| [Group jobs](https://api.github.com/repos/Rusty-Mill/rusty_mill/actions/runs/49370275100/jobs?per_page=100) | required-gate job 151949471834, exact group head/run/attempt 1, success at 19:27:13Z | Independently checked job identity, not a full protected-policy/artifact audit or owner authorization |

These reads succeeded; no access denial, alternative identity or route retry was
needed. No GraphQL mutation or new live GraphQL read was issued. Historical native
entry/response capture is not available in the inspected records. This is an
absence in this evidence set, not proof the provider never exposes the field.

## Four proposed evidence contracts (documentation only)

| Contract | Minimal vocabulary / existing representation | Source-to-field status |
| --- | --- | --- |
| Intent | exact repo/PR/source head/tested base, action, original decision time, issuer/reference/expiry/revocation, owner/Board revision and hold/dependency coverage; Identity, IntentLink, canonical hash | Synthetic fixture only; historical authority UNKNOWN. Eligibility is not an executed action |
| Action acknowledgment | original intent hash, route, expected head, native queue entry/incarnation ID, response correlation echo, received time, attribution | Current path UNKNOWN; UI/timeline cannot prove it. GraphQL response shape documented only |
| Entry-to-group | same native entry ID, immutable group SHA, independently read base and ordered parents, source scope, observation reference/time | GraphQL entry fields documented only; topology observed in sample but edge to native entry UNKNOWN |
| Finality | exact group/run/attempt/workflow/app/job/artifact provenance plus current gates, original-time intent and explicit base-advance grant; existing Check/IntentLink | Sample run/job/topology observed, complete finality authority UNKNOWN; synthetic controls only |

[GitHub's pull-request schema](https://docs.github.com/en/graphql/reference/pulls#enqueuepullrequest)
documents enqueue input `expectedHeadOid`, output `clientMutationId` and
`mergeQueueEntry`. Entry fields include `id`, `pullRequest`, nullable `baseCommit`
and `headCommit`. This describes a possible received-response correlation, not
proof of the approved UI route's request or expected-head enforcement. A preflight
read cannot enforce the head at execution. No mutation was invoked or route
switched. The echo is not provider deduplication and is not a persisted entry
field; after a lost response it cannot be recovered by guessing from a head.
[merge_group webhook documentation](https://docs.github.com/en/webhooks/webhook-events-and-payloads#merge_group)
separates the group checks request from the enqueue response. No webhook was read
or installed, and its documentation alone supplies no historical entry edge.

Verdicts: **intent-to-entry UNKNOWN; entry-to-group UNKNOWN**. Future route review
would need an already retained attributable action acknowledgment with exact head
and stable native incarnation, and independent evidence joining that incarnation
to group/base/parents. Expected-head enforcement on the actual route is another
unestablished prerequisite. If obtaining these requires any new action, route,
permissions or capture mechanism, return for a fresh decision. No queue bypass or
live test is proposed. A successful sample would still not authorize a writer.

## Synthetic qualification and limits

`cases.json` freezes eleven adapter rows: two positive controls and nine
negatives/unknowns, explicitly separating absent references, malformed input and
structurally valid unknown original-intent evidence. `lost-ack.json` separately
freezes a valid pending pre-enqueue intent, its lost-reply outcome, and two
externally attributed same-head group receipts with distinct synthetic entry IDs.
All evidence is synthetic, including original scope and owner decisions.

The tests reuse existing fixture builders and CLI entry points without adding
normalization or policy. The local intent remains valid and retained after the
reply is lost; its outcome is UNKNOWN and not actionable. External group receipts
are unmatched to that local identity, so neither the first same-head entry nor
re-entry can acknowledge it or create another operation. Native entry names are
fixture provenance only, not fields today's evaluator verifies. No production
native receipt verifier or automatic attribution is claimed.

`results.json` records adapter rows/hashes/decisions. Timeline-only evidence now
uses a structurally valid but unknown original snapshot; absence of a reference
is an explicit gap, while malformed null intent remains a separately named input
error. Lost acknowledgment and external re-entry are tested as actual ledger
histories rather than null snapshots or generic TypeErrors.

The recovery test uses SQLite's backup API to freeze a consistent disposable
checkpoint while the valid intent is still pending. It then delivers the lost-reply
and both external-entry receipts to the current DB, restores the older checkpoint
to a different DB file, proves its inbox predates those deliveries, and replays the
retained input history through the existing replay CLI. Both databases converge
to the same single UNKNOWN, non-actionable intent. Original inbox results and
immutable operation decision bytes stay unchanged. Identical delivery is
idempotent; conflicting same-ID receipt is rejected. A later exact synthetic local
acknowledgment is appended prospectively, preserving all previous event results.

This establishes recovery only with a consistent checkpoint AND retained input
history. Losing the lost-reply record or the entire ledger/history leaves outcome
and attribution UNKNOWN. A blank DB or pending-only checkpoint cannot establish
that an action never happened or justify retrying it; the existing offline model
is not a production restore controller. No full-history-loss safety guarantee or
automatic retry permission is claimed. Existing collision/crash tests continue to
exercise immutable group identity and transactional boundaries.

Reproduce from repo root (standard library, disposable databases):

```sh
python3 -m unittest discover -s .github/scripts -p 'test_integration*.py' -q
python3 docs/integration-observe/reproduce.py --output /tmp/p0-normalized.json
cmp docs/integration-observe/results.json /tmp/p0-normalized.json
python3 docs/integration-observe/reproduce_services.py --output /tmp/p0-services.json
cmp docs/integration-observe/service-results.json /tmp/p0-services.json
sha256sum -c docs/integration-replay/SHA256SUMS
sha256sum -c docs/integration-shadow/SHA256SUMS
sha256sum -c docs/integration-observe/SHA256SUMS
sha256sum -c docs/integration-observe/p0/SHA256SUMS
```

No production reader, Board/CI schema, threshold, workflow, transport or service
changes. Independent exact-head review and required CI remain external gates;
normal source integration needs separate authorization. All later slices stop.
