"""Consolidated review regressions: stages, immutable run IDs, trusted denials."""
from __future__ import annotations

import copy
import json
from pathlib import Path
import tempfile
import unittest

from integration_replay import Policy, evaluate, historical, record, replay, snapshot

FIXTURES = Path(__file__).resolve().parents[2] / 'docs/integration-replay'


def retarget(raw: dict, pr: int) -> dict:
    s = copy.deepcopy(raw)
    s['identity']['pr'] = pr
    for e in [s['state_evidence'], s['review']['evidence'], s['authorization']['evidence']] + [c['evidence'] for c in s['checks']]:
        e['scope'] = copy.deepcopy(s['identity'])
    return s


class StageTests(unittest.TestCase):
    def setUp(self) -> None:
        self.pre = json.loads((FIXTURES / 'pre-enqueue-replay.json').read_text())
        self.queued = json.loads((FIXTURES / 'synthetic-replay.json').read_text())
        self.policy = record(Policy, self.pre['policy'])
        self.positive = self.pre['events'][0]['data']

    def test_pre_enqueue_admits_without_group_and_finality_requires_group(self) -> None:
        pre = snapshot(self.positive)
        self.assertTrue(evaluate(pre, self.policy, 200).eligible)
        self.assertEqual(pre.identity.group, '')
        queued = self.queued['events'][0]['data']
        self.assertTrue(evaluate(snapshot(queued), self.policy, 200).eligible)
        queued['checks'] = [c for c in queued['checks'] if c['event'] != 'merge_group']
        denied = evaluate(snapshot(queued), self.policy, 200)
        self.assertFalse(denied.eligible)
        self.assertIn('merge_group_required_ci_provenance', denied.reasons)

    def test_later_group_evidence_cannot_supply_pre_enqueue_pr_ci(self) -> None:
        pre = copy.deepcopy(self.positive)
        post = copy.deepcopy(self.queued['events'][0]['data']['checks'][1])
        post['evidence']['scope'] = copy.deepcopy(pre['identity'])
        post['evidence']['observed_at'] = 201
        pre['checks'] = [post]
        decision = evaluate(snapshot(pre), self.policy, 200)
        self.assertFalse(decision.eligible)
        self.assertIn('pull_request_required_ci_provenance', decision.reasons)
        self.assertIn('stage_incompatible_ci_event', decision.reasons)
        self.assertNotIn('merge_group_required_ci_provenance', decision.reasons)

    def test_pre_enqueue_and_group_recovery_keys_are_distinct_and_linked(self) -> None:
        pre = snapshot(self.positive).identity
        group = snapshot(self.queued['events'][0]['data']).identity
        self.assertNotEqual(pre.key, group.key)
        self.assertEqual(group.pre_enqueue_key, pre.key)
        with tempfile.TemporaryDirectory() as temp:
            doc = json.loads((FIXTURES / 'collision-replay.json').read_text())
            out = replay(doc, Path(temp) / 'db')
        pre_ops = {o['key']: o for o in out['operations'] if o['identity']['stage'] == 'pre_enqueue'}
        for op in out['operations']:
            if op['identity']['stage'] == 'queued_finality':
                self.assertIn(op['pre_enqueue_key'], pre_ops)
                self.assertNotEqual(op['pre_enqueue_key'], op['key'])

    def test_review_negative_reused_run_id_across_event_and_head(self) -> None:
        raw = self.queued['events'][0]['data']
        raw['checks'][1]['run_id'] = raw['checks'][0]['run_id']
        result = evaluate(snapshot(raw), self.policy, 200)
        self.assertFalse(result.eligible)
        self.assertIn('ci_run_identity_reuse', result.reasons)
        self.queued['events'] = [dict(id='review-regression', kind='snapshot', data=raw)]
        with tempfile.TemporaryDirectory() as temp:
            out = replay(self.queued, Path(temp) / 'db')
        self.assertEqual(out['operations'], [])

    def test_run_binding_survives_restart_and_rejects_incompatible_head(self) -> None:
        first = self.queued['events'][0]
        changed = retarget(first['data'], 999)
        changed['identity']['head'] = 'e' * 40
        changed['identity']['parents'][1] = 'e' * 40
        for c in changed['checks']:
            if c['event'] == 'pull_request':
                c['head'] = 'e' * 40
            c['evidence']['scope'] = copy.deepcopy(changed['identity'])
        for e in [changed['state_evidence'], changed['review']['evidence'], changed['authorization']['evidence']]:
            e['scope'] = copy.deepcopy(changed['identity'])
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / 'db'
            replay({**self.queued, 'events': [first]}, path)
            out = replay({**self.queued, 'events': [dict(id='incompatible-head', kind='snapshot', data=changed)]}, path)
        self.assertFalse(out['results'][0]['eligible'])
        self.assertIn('ci_run_identity_reuse', out['results'][0]['reasons'])
        self.assertEqual(len(out['operations']), 1)

    def test_untrusted_denial_is_missing_provenance_same_authority_rules(self) -> None:
        for field in ['authorization', 'review']:
            for actor, origin in [('untrusted', 'owner_supplied'), ('untrusted', 'public'),
                                  ('owner' if field == 'authorization' else 'reviewer', 'unknown')]:
                raw = copy.deepcopy(self.positive)
                raw[field]['approved'] = False
                raw[field]['actor'] = actor
                raw[field]['evidence']['origin'] = origin
                for c in raw['checks']:
                    c['evidence']['origin'] = 'public'
                for e in [raw['state_evidence'],raw['review']['evidence'],raw['authorization']['evidence']]:
                    if e['origin'] == 'synthetic':
                        e['origin'] = 'owner_supplied'
                row = dict(repo=self.policy.repo, pr=1, at=200, operation='enqueue', source='fixture', snapshot=raw)
                result = historical(row, self.policy)
                with self.subTest(field=field, actor=actor, origin=origin):
                    self.assertFalse(result['simulated_eligible'])
                    self.assertEqual(result['discrepancy'], 'missing_provenance')
        raw['authorization'].update(approved=False, actor='owner')
        raw['authorization']['evidence']['origin'] = 'owner_supplied'
        row['snapshot'] = raw
        self.assertEqual(historical(row, self.policy)['discrepancy'], 'expected_policy_difference')
        raw['authorization']['evidence']['origin'] = 'public'
        self.assertEqual(historical(row, self.policy)['discrepancy'], 'missing_provenance')

    def test_conflicting_historical_run_bindings_reject_both_independent_of_order(self) -> None:
        first = copy.deepcopy(self.positive)
        second = retarget(first, 2)
        second['identity']['head'] = 'e' * 40
        second['checks'][0]['head'] = 'e' * 40
        for raw in [first, second]:
            for e in [raw['state_evidence'],raw['review']['evidence'],raw['authorization']['evidence']] + [c['evidence'] for c in raw['checks']]:
                e['scope'] = copy.deepcopy(raw['identity'])
                e['origin'] = 'owner_supplied'
        rows = [dict(repo=self.policy.repo, pr=r['identity']['pr'], at=200, operation='enqueue',
                     source='fixture', snapshot=r) for r in [first, second]]
        with tempfile.TemporaryDirectory() as temp:
            for n, ordered in enumerate([rows, list(reversed(rows))]):
                out = replay({**self.pre, 'events': [], 'historical': ordered}, Path(temp) / str(n))
                self.assertTrue(all(not r['simulated_eligible'] for r in out['historical']))
                self.assertTrue(all('ci_run_identity_reuse' in r['reasons'] for r in out['historical']))

    def test_historical_enqueue_and_merge_apply_different_stage_reasons(self) -> None:
        for op, stage in [('enqueue', 'pre_enqueue'), ('merge', 'queued_finality')]:
            row = dict(repo=self.policy.repo, pr=1, at=200, operation=op, source='fixture', snapshot=None)
            result = historical(row, self.policy)
            self.assertEqual(result['stage'], stage)
            self.assertEqual('merge_group_required_ci_provenance' in result['reasons'], op == 'merge')


if __name__ == '__main__':
    unittest.main()
