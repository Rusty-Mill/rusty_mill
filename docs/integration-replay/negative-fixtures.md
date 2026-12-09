# Negative fixture inventory

Each event below must produce zero admissions through the replay CLI. The
`positive` event is the synthetic positive control; it is the only admitted event.
The additional `wrong_parents` case exercises the pure evaluator and CLI rejection.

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
| `wrong_parents` | ineligible / boundary rejection |

The collision fixture adds early/lost receipts, immutable re-entry, old failure and
old removal after re-entry, and acknowledgement reconciliation. Tests add a current
owner hold, authorization revocation, out-of-order revisions, exact duplicates,
conflicting event IDs/revisions, unmatched/early receipts, and crash/restart before
and after all six collision events (12 crash points).
