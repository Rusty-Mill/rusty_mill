"""Local-only supplemental owner observations; never infer an immutable permission scope.

Public evidence joins are supplied files, collected separately. This module has
no network adapter. Public CI uses synthetic inputs and the public-only replay.
"""
from __future__ import annotations

import copy
from datetime import datetime
from typing import Any


def instant(value: str) -> datetime:
    if not isinstance(value, str):
        raise ValueError("supplement timestamp must be a string")
    parsed = datetime.fromisoformat(value.replace('Z', '+00:00'))
    if parsed.tzinfo is None:
        raise ValueError('supplement timestamps require an explicit timezone')
    return parsed


def epoch(value: str) -> int:
    return int(instant(value).timestamp())


def join_owner_observations(document: dict[str, Any], supplement: dict[str, Any],
                            public: dict[str, Any]) -> tuple[dict[str, Any], list[dict[str, Any]]]:
    """Attach observations only to the exact observed enqueue, keeping scope unknown.

    A recorded approval observation has no stated immutable scope, expiry or
    revocation interval. It cannot populate a head-bound authorization. Public
    candidate groups/reviews are reported separately and never selected by time
    proximity. Independently scoped evidence uses the existing Snapshot format;
    the evaluator remains the sole permission decision implementation.
    """
    from integration_replay import Policy, asdict, historical, record, unknown_snapshot

    if set(supplement) != {'version', 'observations'} or supplement['version'] != 1:
        raise ValueError('invalid owner-observation document')
    if public.get('version') != 1 or public.get('repo') != document['policy']['repo']:
        raise ValueError('public join repository/version mismatch')
    if not isinstance(supplement['observations'], list) or not isinstance(public.get('prs'), list):
        raise ValueError('invalid observation/public join rows')
    result = copy.deepcopy(document)
    reports = []
    seen = set()
    for index, observation in enumerate(supplement['observations']):
        if not isinstance(observation, dict) or set(observation) != {'repo', 'pr', 'observed_at', 'enqueue_at', 'event_url'}:
            raise ValueError('invalid owner observation fields')
        repo, pr = observation['repo'], observation['pr']
        observed, enqueued = epoch(observation['observed_at']), epoch(observation['enqueue_at'])
        if repo != document['policy']['repo'] or type(pr) is not int or pr < 1 or instant(observation['observed_at']) > instant(observation['enqueue_at']):
            raise ValueError('invalid observation target/time')
        target = (repo, pr, enqueued)
        if target in seen:
            raise ValueError('duplicate owner-observation target')
        seen.add(target)
        candidates = [p for p in public['prs'] if p['pr'] == pr]
        if len(candidates) != 1:
            raise ValueError('missing or ambiguous public PR join')
        facts = candidates[0]
        events = [e for e in facts['timeline'] if e['event'] == 'added_to_merge_queue'
                  and e['created_at'] is not None and instant(e['created_at']) == instant(observation['enqueue_at'])
                  and observation['event_url'] == f'https://github.com/{repo}/pull/{pr}#event-{e["id"]}']
        rows = [r for r in result['historical'] if (r['repo'], r['pr'], r['at']) == target
                and r['operation'] == 'enqueue']
        if len(events) != 1 or len(rows) != 1:
            raise ValueError('exact public event and replay row join required')
        row = rows[0]
        before_decision = historical(row, record(Policy, result['policy']))
        s = asdict(unknown_snapshot(repo, pr, "pre_enqueue")) if row['snapshot'] is None else row['snapshot']
        # Keep any independently scoped evidence already supplied. This new
        # observation adds no scope and must not overwrite that evidence.
        if s['authorization']['approved'] is None:
            s['authorization'] = dict(actor='unbound_owner_observation', approved=True,
                                     evidence=dict(origin='owner_supplied', source=f'local-observation:{index}',
                                                   observed_at=observed, expires_at=0,
                                                   scope=dict(repo=repo, pr=pr)))
        row['snapshot'] = s
        decision = historical(row, record(Policy, result['policy']))
        gate_names = {
            'identity_or_parent_provenance': 'exact stage-appropriate head/base identity (plus immutable group/parents at finality)',
            'state_provenance': 'historical state/holds/blockers provenance',
            'closed_draft_conflicted_or_unknown': 'open/non-draft/conflict-free truth at decision time',
            'unknown_principals': 'historical author/controller attribution',
            'hold_blocker_or_unknown': 'explicit empty owner holds/blockers',
            'independent_current_head_review': 'independently attributable current-head review effective at decision time',
            'current_trusted_authorization': 'owner issuer, immutable approved scope, validity and revocation interval',
            'dependency_unsatisfied_or_unknown': 'dependency set and exact satisfied heads',
            'pull_request_required_ci_provenance': 'PR workflow/check/head/base/app provenance green by decision time',
            'merge_group_required_ci_provenance': 'protected group gate provenance green by decision time',
        }
        groups = []
        for group in sorted(facts['groups'], key=lambda g: (g['created_at'], g['run_id'])):
            parents = group['parents']
            head = parents[1] if len(parents) == 2 else None
            reviews = [r for r in facts['reviews'] if r['commit'] == head
                       and r['state'] == 'APPROVED' and epoch(r['submitted_at']) <= enqueued
                       and r['actor'] != facts['current_author']]
            groups.append(dict(run_id=group['run_id'], attempt=group['attempt'], group=group['head'],
                               source=f'https://api.github.com/repos/{repo}/actions/runs/{group["run_id"]}',
                               parents_source=f'https://api.github.com/repos/{repo}/git/commits/{group["head"]}',
                               workflow=group.get('workflow'), event=group.get('event'),
                               parents=parents, created_at=group['created_at'], gates=group['gates'],
                               candidate_origin='public', enqueue_binding='unknown',
                               independent_approved_reviews_on_parent_before_enqueue=reviews,
                               group_existed_by_enqueue=epoch(group['created_at']) <= enqueued))
        reports.append(dict(pr=pr, observed_at=observation['observed_at'], enqueue_at=observation['enqueue_at'],
                            event_url=observation['event_url'], observed_enqueue_head=events[0]['head_sha'],
                            stage=decision['stage'], owner_observation_present=True, owner_immutable_scope_joined=False,
                            public_group_candidates=groups,
                            eligible_before=before_decision['simulated_eligible'],
                            reasons_before=before_decision['reasons'],
                            simulated_eligible=decision['simulated_eligible'],
                            missing_gates=[gate_names.get(reason, reason) for reason in decision['reasons']],
                            evaluator_reasons=decision['reasons'],
                            cross_entry_authorization_carried=False))
    return result, reports
