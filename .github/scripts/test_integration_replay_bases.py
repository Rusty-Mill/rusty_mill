"""Stacked-queue regression: original CI base differs from protected first parent."""
from __future__ import annotations

import copy
import json
from pathlib import Path
import tempfile
import unittest

from integration_replay import Policy, evaluate, record, replay, snapshot

FIXTURES = Path(__file__).resolve().parents[2] / 'docs/integration-replay'


class BaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.document = json.loads((FIXTURES / 'unequal-bases-replay.json').read_text())
        self.pre = self.document['events'][0]['data']
        self.queued = self.document['events'][1]['data']
        self.policy = record(Policy, self.document['policy'])

    def test_unequal_bases_verified_original_receipt_and_explicit_authority(self) -> None:
        q = snapshot(self.queued)
        self.assertNotEqual(q.identity.base, q.identity.group_base)
        self.assertEqual(q.checks[0].base, q.identity.base)
        self.assertEqual(q.checks[1].base, q.identity.group_base)
        self.assertTrue(evaluate(q, self.policy, 200).eligible)
        self.assertEqual(q.intent_link.key, snapshot(self.pre).identity.key)
        with tempfile.TemporaryDirectory() as tmp:
            db = Path(tmp) / 'db'
            initial = replay(self.document, db)
            restarted = replay(self.document, db)
        self.assertEqual(initial, restarted)
        self.assertEqual(len(initial['operations']), 2)
        group = next(o for o in initial['operations'] if o['identity']['stage'] == 'queued_finality')
        self.assertEqual(group['pre_enqueue_key'], snapshot(self.pre).identity.key)
        self.assertNotEqual(group['pre_enqueue_key'], group['key'])

    def test_missing_mismatched_unattributable_link_or_ineligible_original_intent(self) -> None:
        mutations = [
            ('missing', ['intent_link'], None, 'original_intent_link_missing'),
            ('key', ['intent_link','key'], 'wrong', 'original_intent_link_mismatch_or_provenance'),
            ('origin', ['intent_link','evidence','origin'], 'inferred', 'original_intent_link_mismatch_or_provenance'),
            ('original_hold', ['intent_link','intent','holds'], ['owner hold'], 'original_intent_not_eligible'),
            ('original_revocation', ['intent_link','intent','authorization','approved'], False, 'original_intent_not_eligible'),
        ]
        for name, path, value, reason in mutations:
            q = copy.deepcopy(self.queued)
            target = q
            for key in path[:-1]:
                target = target[key]
            target[path[-1]] = value
            with self.subTest(case=name):
                result = evaluate(snapshot(q), self.policy, 200)
                self.assertFalse(result.eligible)
                self.assertIn(reason, result.reasons)
        q = copy.deepcopy(self.queued)
        q['intent_link']['intent']['identity']['base'] = q['identity']['group_base']
        self.assertIn('original_intent_link_mismatch_or_provenance', evaluate(snapshot(q), self.policy, 200).reasons)

    def test_base_advance_requires_current_explicit_trusted_permission_and_no_hold(self) -> None:
        for path, value in [(['approved'], None), (['approved'], False), (['actor'], 'untrusted'),
                            (['evidence','origin'], 'public'), (['evidence','expires_at'], 200)]:
            q = copy.deepcopy(self.queued)
            target = q['intent_link']['base_advance']
            for key in path[:-1]:
                target = target[key]
            target[path[-1]] = value
            with self.subTest(path=path, value=value):
                result = evaluate(snapshot(q), self.policy, 200)
                self.assertFalse(result.eligible)
                self.assertIn('base_advance_authorization_required', result.reasons)
        q = copy.deepcopy(self.queued)
        q['holds'] = ['owner hold']
        self.assertIn('hold_blocker_or_unknown', evaluate(snapshot(q), self.policy, 200).reasons)

    def test_neither_base_can_replace_the_other_check_provenance(self) -> None:
        for idx, wrong_base, reason in [(0, self.queued['identity']['group_base'], 'pull_request_required_ci_provenance'),
                                        (1, self.queued['identity']['base'], 'merge_group_required_ci_provenance')]:
            q = copy.deepcopy(self.queued)
            q['checks'][idx]['base'] = wrong_base
            result = evaluate(snapshot(q), self.policy, 200)
            self.assertFalse(result.eligible)
            self.assertIn(reason, result.reasons)


if __name__ == '__main__':
    unittest.main()
