# Negative fixture inventory

Every non-positive event in `synthetic-replay.json` must produce zero admissions
through the CLI. `pre-enqueue-replay.json` adds a positive without a group.
`wrong_parents` is also checked directly and rejected at the CLI boundary.

| Fixture | Expected |
| --- | --- |
| `positive` | eligible |
| `open_False` | ineligible |
| `draft_True` | ineligible |
| `conflicted_True` | ineligible |
| `open_None` | ineligible |
| `draft_None` | ineligible |
| `conflicted_None` | ineligible |
| `author_None` | ineligible |
| `controller_None` | ineligible |
| `holds_['owner hold']` | ineligible |
| `blockers_['blocked']` | ineligible |
| `holds_None` | ineligible |
| `blockers_None` | ineligible |
| `dependencies_None` | ineligible |
| `review_revoked` | ineligible |
| `review_unknown` | ineligible |
| `review_untrusted` | ineligible |
| `review_stale_head` | ineligible |
| `review_wrong_base` | ineligible |
| `review_expired` | ineligible |
| `review_future` | ineligible |
| `review_unknown_origin` | ineligible |
| `review_inferred` | ineligible |
| `review_no_source` | ineligible |
| `authorization_revoked` | ineligible |
| `authorization_unknown` | ineligible |
| `authorization_untrusted` | ineligible |
| `authorization_stale_head` | ineligible |
| `authorization_wrong_base` | ineligible |
| `authorization_expired` | ineligible |
| `authorization_future` | ineligible |
| `authorization_unknown_origin` | ineligible |
| `authorization_inferred` | ineligible |
| `authorization_no_source` | ineligible |
| `self_review` | ineligible |
| `controller_review` | ineligible |
| `public_authorization_not_permission` | ineligible |
| `branch_wrong_repo` | ineligible |
| `group_wrong_repo` | ineligible |
| `branch_wrong_workflow` | ineligible |
| `group_wrong_workflow` | ineligible |
| `branch_wrong_check` | ineligible |
| `group_wrong_check` | ineligible |
| `branch_wrong_app` | ineligible |
| `group_wrong_app` | ineligible |
| `branch_wrong_head` | ineligible |
| `group_wrong_head` | ineligible |
| `branch_wrong_base` | ineligible |
| `group_wrong_base` | ineligible |
| `branch_wrong_event` | ineligible |
| `group_wrong_event` | ineligible |
| `branch_failed` | ineligible |
| `group_failed` | ineligible |
| `branch_pending` | ineligible |
| `group_pending` | ineligible |
| `branch_unknown_run` | ineligible |
| `group_unknown_run` | ineligible |
| `branch_invalid_attempt` | ineligible |
| `group_invalid_attempt` | ineligible |
| `branch_stale_scope` | ineligible |
| `group_stale_scope` | ineligible |
| `branch_expired` | ineligible |
| `group_expired` | ineligible |
| `state_stale` | ineligible |
| `state_inferred` | ineligible |
| `missing_group_ci` | ineligible |
| `duplicate_group_ci` | ineligible |
| `dependency_changed` | ineligible |
| `dependency_unknown` | ineligible |
| `reuse_run_id_across_event_and_head` | ineligible |
| `wrong_parents` | ineligible / boundary rejection |

Additional stage and review regressions:

- Pre-enqueue cannot use later group evidence as PR CI; finality without group CI fails.
- Pre-enqueue and group recovery keys are distinct and linked.
- Reused run ID across incompatible event/head identities produces no operation.
- Durable run binding survives restart; incompatible head reuse is rejected.
- Contradictory historical run bindings reject affected rows in either order.
- Untrusted issuer, public authorization origin, unknown review origin and revoked trusted evidence are classified with shared authority predicates.
- The collision fixture uses two pre-enqueue intents and two group incarnations, lost acknowledgements, stale prior failure/removal, and reconciliation. Ten events create 20 crash/restart boundaries.
- Other tests retain current holds, changed dependencies, duplicates/out-of-order revisions, exact event joins, fractional time validation and unmatched/early receipts.

Unequal-base regressions (`test_integration_replay_bases.py`) enumerate missing
link, mismatched key, inferred link origin, original owner hold, original revoked
authorization, rewritten original base, missing/false/untrusted/public/expired
base-advance permission, current hold, PR CI relabeled to the group parent and
group CI relabeled to the original tested base. The positive exercises a verified
original receipt and explicit synthetic advance authority, including duplicate
replay and restart. These are fixtures, not historical owner permissions.

Embedded-binding regressions (`test_integration_replay_bindings.py`) cover the
review's embedded-only run 9001 case, original-time validation after expiry,
restart with a conflicting source head, before/after commit crashes, duplicate
replay, mismatched link, unknown receipt origin, unknown check origin, check
observed after the original decision, original authorization denial, historical
contradictions in either order, unverified evidence not poisoning direct facts,
and a valid explicitly authorized newer-base transition. All use disposable
files/databases and synthetic decisions; none supplies historical owner permission.
