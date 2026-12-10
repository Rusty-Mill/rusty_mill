"""Synthetic local owner observations: exact event join, no scope carry-forward."""
from __future__ import annotations

import copy
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from integration_replay import Policy, asdict, evaluate, record, snapshot, unknown_snapshot
from integration_replay_join import join_owner_observations

ROOT = Path(__file__).resolve().parents[2]


class JoinTests(unittest.TestCase):
    def setUp(self) -> None:
        self.repo = 'Rusty-Mill/rusty_mill'
        self.observation = dict(repo=self.repo, pr=1, observed_at='1970-01-01T00:02:30Z',
                                enqueue_at='1970-01-01T00:03:20Z',
                                event_url=f'https://github.com/{self.repo}/pull/1#event-123')
        self.supplement = dict(version=1, observations=[self.observation])
        row = dict(repo=self.repo, pr=1, at=200, operation='enqueue', source='fixture:public', snapshot=None)
        self.document = dict(version=2, now=200, policy=dict(repo=self.repo, reviewers=['reviewer'],
                             authorizers=['unbound_owner_observation'], synthetic=False), events=[], historical=[row])
        event = dict(id=123, event='added_to_merge_queue', created_at='1970-01-01T00:03:20Z', head_sha=None)
        group = dict(run_id=11, attempt=1, head='c' * 40, parents=['a' * 40, 'b' * 40],
                     created_at='1970-01-01T00:03:21Z', gates=[dict(name='required-gate', conclusion='success',
                     completed_at='1970-01-01T00:04:00Z')])
        self.public = dict(version=1, repo=self.repo, prs=[dict(pr=1, current_author='builder',
                           timeline=[event], groups=[group], reviews=[])])

    def test_unbound_approval_observation_cannot_fill_other_gates(self) -> None:
        before = copy.deepcopy(self.document)
        joined, reports = join_owner_observations(self.document, self.supplement, self.public)
        self.assertEqual(self.document, before)
        s = snapshot(joined['historical'][0]['snapshot'])
        self.assertTrue(s.authorization.approved)
        self.assertEqual(s.authorization.evidence.origin, 'owner_supplied')
        self.assertNotEqual(s.authorization.evidence.scope, asdict(s.identity))
        self.assertFalse(evaluate(s, record(Policy, joined['policy']), 200).eligible)
        self.assertFalse(reports[0]['simulated_eligible'])
        self.assertIn('current_trusted_authorization', reports[0]['evaluator_reasons'])
        self.assertFalse(reports[0]['public_group_candidates'][0]['group_existed_by_enqueue'])

    def test_no_cross_entry_or_cross_head_authorization(self) -> None:
        later = copy.deepcopy(self.document['historical'][0])
        later['at'] = 250
        self.document['historical'].append(later)
        joined, _ = join_owner_observations(self.document, self.supplement, self.public)
        self.assertTrue(joined['historical'][0]['snapshot']['authorization']['approved'])
        self.assertIsNone(joined['historical'][1]['snapshot'])

    def test_exact_event_id_target_timestamp_and_unique_observation_required(self) -> None:
        for field, value in [('event_url', f'https://github.com/{self.repo}/pull/1#event-999'),
                             ('enqueue_at', '1970-01-01T00:03:22Z'), ('pr', 2)]:
            with self.subTest(field=field):
                altered = copy.deepcopy(self.supplement)
                altered['observations'][0][field] = value
                with self.assertRaises(ValueError):
                    join_owner_observations(self.document, altered, self.public)
        self.supplement['observations'].append(self.observation)
        with self.assertRaises(ValueError):
            join_owner_observations(self.document, self.supplement, self.public)

    def test_fractional_late_observation_and_timezone_free_time_are_rejected(self) -> None:
        for stamp in ['1970-01-01T00:03:20.5Z', '1970-01-01T00:02:30']:
            self.observation['observed_at'] = stamp
            with self.assertRaises(ValueError):
                join_owner_observations(self.document, self.supplement, self.public)

    def test_existing_independently_scoped_evidence_is_preserved(self) -> None:
        fixture = json.loads((ROOT / 'docs/integration-replay/synthetic-replay.json').read_text())
        good = json.loads((ROOT / 'docs/integration-replay/pre-enqueue-replay.json').read_text())['events'][0]['data']
        for e in [good['state_evidence'],good['review']['evidence'],good['authorization']['evidence']] + [c['evidence'] for c in good['checks']]:
            e['origin'] = 'owner_supplied'
        self.document['historical'][0]['snapshot'] = good
        self.document['policy']['authorizers'] = ['owner']
        joined, reports = join_owner_observations(self.document, self.supplement, self.public)
        self.assertEqual(joined['historical'][0]['snapshot']['authorization'], good['authorization'])
        self.assertTrue(reports[0]['simulated_eligible'])
        self.assertEqual(reports[0]['missing_gates'], [])

    def test_entry_point_delta_is_computed_and_default_needs_no_private_files(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp)
            for name, data in [('input', self.document), ('owner', self.supplement), ('public', self.public)]:
                (p / f'{name}.json').write_text(json.dumps(data))
            entry = ROOT / '.github/scripts/integration_replay.py'
            args = [sys.executable,str(entry),str(p / 'input.json'),'--db',str(p / 'replay.db'),
                    '--owner-observations',str(p / 'owner.json'),'--public-joins',str(p / 'public.json')]
            result = subprocess.run(args, text=True, capture_output=True, check=False)
            self.assertEqual(result.returncode, 0, result.stderr)
            out = json.loads(result.stdout)
            self.assertEqual(out['supplement']['owner_observation_presence_after'], 1)
            self.assertEqual(out['supplement']['admissions_before'], 0)
            self.assertEqual(out['supplement']['admissions_after'], 0)
            args = [sys.executable,str(entry),str(p / 'input.json'),'--db',str(p / 'default.db')]
            result = subprocess.run(args, text=True, capture_output=True, check=False)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertNotIn('supplement', json.loads(result.stdout))


if __name__ == '__main__':
    unittest.main()
