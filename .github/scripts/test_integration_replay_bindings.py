"""Disposable regressions for embedded CI evidence, original time and atomic persistence."""
from __future__ import annotations

import copy
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest

from integration_replay import Policy, record, replay, snapshot, verified_checks

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / 'docs/integration-replay'
ENTRY = ROOT / '.github/scripts/integration_replay.py'


def evidence_objects(value):
    if isinstance(value, dict):
        if 'origin' in value and 'scope' in value:
            yield value
        for child in value.values():
            yield from evidence_objects(child)
    elif isinstance(value, list):
        for child in value:
            yield from evidence_objects(child)


class EmbeddedBindingTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.directory = Path(self.temp.name)
        self.document = json.loads((FIXTURES / 'unequal-bases-replay.json').read_text())
        self.queued = self.document['events'][1]['data']
        link = self.queued['intent_link']
        link['decided_at'] = 150
        link['intent']['checks'][0]['run_id'] = 9001
        # Original evidence is valid when it was used, expired by finality.
        for e in evidence_objects(link['intent']):
            e['expires_at'] = 180
        self.document['events'] = [dict(id='embedded-only', kind='snapshot', data=self.queued)]
        self.policy = record(Policy, self.document['policy'])

    def conflicting_pre(self) -> dict:
        pre = copy.deepcopy(self.queued['intent_link']['intent'])
        pre['identity']['pr'] = 2
        pre['identity']['head'] = 'e' * 40
        pre['checks'][0]['head'] = 'e' * 40
        for e in evidence_objects(pre):
            e['scope'] = copy.deepcopy(pre['identity'])
            e['expires_at'] = 201
        return pre

    def run_cli(self, document: dict, db: Path, crash: str | None = None) -> subprocess.CompletedProcess:
        path = self.directory / 'input.json'
        path.write_text(json.dumps(document))
        args = [sys.executable, str(ENTRY), str(path), '--db', str(db)]
        if crash:
            args += ['--crash-at', crash]
        return subprocess.run(args, capture_output=True, text=True, check=False)

    def bindings(self, db: Path) -> dict:
        with sqlite3.connect(db) as connection:
            return {run: tuple(json.loads(binding)) for run, binding in connection.execute('SELECT run_id,binding FROM ci_runs')}

    def test_review_reproduction_embedded_binding_persists_and_blocks_restart_reuse(self) -> None:
        db = self.directory / 'db'
        initial = self.run_cli(self.document, db)
        self.assertEqual(initial.returncode, 0, initial.stderr)
        self.assertTrue(json.loads(initial.stdout)['results'][0]['eligible'])
        bindings = self.bindings(db)
        self.assertEqual(set(bindings), {101, 102, 9001})
        self.assertEqual(bindings[9001], snapshot(self.queued['intent_link']['intent']).checks[0].run_binding)
        next_document = {**self.document, 'events': [dict(id='conflicting-intent',kind='snapshot',data=self.conflicting_pre())]}
        restarted = self.run_cli(next_document, db)
        self.assertEqual(restarted.returncode, 0, restarted.stderr)
        output = json.loads(restarted.stdout)
        self.assertFalse(output['results'][0]['eligible'])
        self.assertIn('ci_run_identity_reuse', output['results'][0]['reasons'])
        self.assertEqual(len(output['operations']), 1)
        self.assertEqual(self.bindings(db), bindings)

    def test_direct_and_embedded_use_same_provenance_path_at_original_time(self) -> None:
        q = snapshot(self.queued)
        direct = verified_checks(q.intent_link.intent, self.policy, 150)
        self.assertEqual([c.run_id for c in direct], [9001])
        self.assertEqual(verified_checks(q.intent_link.intent, self.policy, 200), [])
        embedded = verified_checks(q, self.policy, 200)
        self.assertEqual({c.run_id for c in embedded}, {101, 102, 9001})
        self.assertEqual(next(c for c in embedded if c.run_id == 9001).run_binding, direct[0].run_binding)

    def test_bindings_and_event_are_atomic_before_after_crash_and_duplicate(self) -> None:
        for crash, code in [('before_commit',71),('after_commit',72)]:
            with self.subTest(boundary=crash):
                db = self.directory / crash
                result = self.run_cli(self.document, db, crash)
                self.assertEqual(result.returncode, code, result.stderr)
                self.assertEqual(set(self.bindings(db)), set() if crash == 'before_commit' else {101,102,9001})
                with sqlite3.connect(db) as conn:
                    expected = 0 if crash == 'before_commit' else 1
                    for table in ['inbox','snapshots','operations']:
                        self.assertEqual(conn.execute(f'SELECT count(*) FROM {table}').fetchone()[0], expected)
                first = self.run_cli(self.document, db)
                duplicate = self.run_cli(self.document, db)
                self.assertEqual(first.returncode, 0, first.stderr)
                self.assertEqual(first.stdout, duplicate.stdout)
                self.assertEqual(set(self.bindings(db)), {101,102,9001})

    def test_unbound_or_unverified_original_evidence_never_poisons_registry(self) -> None:
        mutations = [(['key'],'wrong'), (['evidence','origin'],'unknown'),
                     (['intent','checks',0,'evidence','origin'],'unknown'),
                     (['intent','checks',0,'evidence','observed_at'],151),
                     (['intent','authorization','approved'],False)]
        for index, (path, value) in enumerate(mutations):
            q = copy.deepcopy(self.queued)
            target = q['intent_link']
            for key in path[:-1]:
                target = target[key]
            target[path[-1]] = value
            db = self.directory / f'unverified-{index}'
            output = replay({**self.document,'events':[dict(id='unverified',kind='snapshot',data=q)]},db)
            with self.subTest(path=path):
                self.assertFalse(output['results'][0]['eligible'])
                self.assertNotIn(9001,self.bindings(db))
                next_out = replay({**self.document,'events':[dict(id='independent',kind='snapshot',data=self.conflicting_pre())]},db)
                self.assertTrue(next_out['results'][0]['eligible'])

    def history_document(self, q: dict, pre: dict) -> dict:
        document = copy.deepcopy(self.document)
        document['policy']['synthetic'] = False
        for raw in [q,pre]:
            for e in evidence_objects(raw):
                e['origin'] = 'owner_supplied'
        document['events'] = []
        document['historical'] = [dict(repo=self.policy.repo,pr=1,at=200,operation='merge',source='fixture:finality',snapshot=q),
                                  dict(repo=self.policy.repo,pr=2,at=200,operation='enqueue',source='fixture:pre',snapshot=pre)]
        return document

    def test_historical_embedded_conflict_rejects_both_rows_in_either_order(self) -> None:
        document = self.history_document(copy.deepcopy(self.queued),self.conflicting_pre())
        for index, rows in enumerate([document['historical'], list(reversed(document['historical']))]):
            process = self.run_cli({**document,'historical':rows},self.directory / f'history-{index}')
            self.assertEqual(process.returncode,0,process.stderr)
            output = json.loads(process.stdout)
            self.assertTrue(all(not r['simulated_eligible'] for r in output['historical']))
            self.assertTrue(all('ci_run_identity_reuse' in r['reasons'] for r in output['historical']))

    def test_historical_unverified_embedded_claim_does_not_block_verified_direct_row(self) -> None:
        mutations = [(['evidence','origin'],'unknown'),
                     (['intent','checks',0,'evidence','origin'],'unknown'),
                     (['intent','authorization','approved'],False)]
        for index, (path, value) in enumerate(mutations):
            document = self.history_document(copy.deepcopy(self.queued),self.conflicting_pre())
            target = document['historical'][0]['snapshot']['intent_link']
            for key in path[:-1]:
                target = target[key]
            target[path[-1]] = value
            output = replay(document,self.directory / f'unverified-history-{index}')
            with self.subTest(path=path):
                self.assertFalse(output['historical'][0]['simulated_eligible'])
                self.assertTrue(output['historical'][1]['simulated_eligible'])

    def test_valid_newer_base_transition_stays_eligible_with_original_binding(self) -> None:
        db = self.directory / 'advance'
        initial = replay(self.document, db)
        self.assertTrue(initial['results'][0]['eligible'])
        q = copy.deepcopy(self.queued)
        q['revision'] += 1
        q['identity']['group_base'] = 'e' * 40
        q['identity']['group'] = 'f' * 40
        q['identity']['parents'][0] = 'e' * 40
        q['checks'][1].update(head='f' * 40,base='e' * 40,run_id=103)
        # New explicit current authority; the original receipt stays unchanged.
        current_evidence = [q['state_evidence'],q['review']['evidence'],q['authorization']['evidence'],
                            q['intent_link']['evidence'],q['intent_link']['base_advance']['evidence']]
        current_evidence += [c['evidence'] for c in q['checks']]
        for e in current_evidence:
            e['scope'] = copy.deepcopy(q['identity'])
        updated = replay({**self.document,'events':[dict(id='newer-group',kind='snapshot',data=q)]},db)
        self.assertTrue(updated['results'][0]['eligible'])
        self.assertEqual(set(self.bindings(db)),{101,102,103,9001})
        self.assertEqual(len(updated['operations']),2)


if __name__ == '__main__':
    unittest.main()
