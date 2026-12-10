"""End-to-end offline controller conformance, including real process crashes."""
from __future__ import annotations

import ast
import copy
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest

import integration_replay as replay

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / 'docs/integration-replay'
ENTRY = Path(replay.__file__)


class ReplayTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.path = Path(self.temp.name)
        self.document = json.loads((FIXTURES / 'synthetic-replay.json').read_text())
        self.positive = copy.deepcopy(self.document['events'][0]['data'])

    def run_cli(self, document: dict, name: str = 'db', crash: str | None = None) -> subprocess.CompletedProcess:
        source = self.path / 'input.json'
        source.write_text(json.dumps(document))
        args = [sys.executable, str(ENTRY), str(source), '--db', str(self.path / name)]
        if crash:
            args += ['--crash-at', crash]
        return subprocess.run(args, capture_output=True, text=True, check=False)

    def test_every_negative_fixture_zero_false_admissions_through_entry_point(self) -> None:
        result = self.run_cli(self.document)
        self.assertEqual(result.returncode, 0, result.stderr)
        output = json.loads(result.stdout)
        self.assertTrue(output['simulated_only'])
        admitted = [e['id'] for e, r in zip(self.document['events'], output['results']) if r.get('eligible')]
        self.assertEqual(admitted, ['positive'])
        self.assertEqual(len(output['operations']), 1)
        for event, result in zip(self.document['events'][1:], output['results'][1:]):
            with self.subTest(negative=event['id']):
                self.assertFalse(result['eligible'])
                self.assertTrue(result['reasons'])

    def test_pre_enqueue_positive_control_through_entry_point(self) -> None:
        doc = json.loads((FIXTURES / 'pre-enqueue-replay.json').read_text())
        result = self.run_cli(doc)
        self.assertEqual(result.returncode, 0, result.stderr)
        out = json.loads(result.stdout)
        self.assertTrue(out['results'][0]['eligible'])
        self.assertEqual(out['operations'][0]['identity']['stage'], 'pre_enqueue')
        self.assertEqual(out['operations'][0]['identity']['group'], '')

    def test_evaluator_is_pure_and_missing_parents_cannot_admit(self) -> None:
        raw = copy.deepcopy(self.positive)
        raw['identity']['parents'] = []
        original = copy.deepcopy(raw)
        decision = replay.evaluate(replay.snapshot(raw), replay.record(replay.Policy, self.document['policy']), 200)
        self.assertFalse(decision.eligible)
        self.assertEqual(raw, original)
        self.document['events'] = [dict(id='invalid', kind='snapshot', data=raw)]
        self.assertEqual(self.run_cli(self.document).returncode, 2)

    def test_positive_owner_supplied_authorization_and_satisfied_dependency(self) -> None:
        good = self.positive
        def permitted_origins(value):
            if isinstance(value, dict):
                if value.get('origin') == 'synthetic':
                    value['origin'] = 'owner_supplied'
                for child in value.values():
                    permitted_origins(child)
            elif isinstance(value, list):
                for child in value:
                    permitted_origins(child)
        permitted_origins(good)
        good['authorization']['evidence']['origin'] = 'owner_supplied'
        good['review']['evidence']['origin'] = 'public'
        good['state_evidence']['origin'] = 'public'
        for c in good['checks']:
            c['evidence']['origin'] = 'public'
        good['dependencies'] = [dict(pr=999, required_head='e' * 40, merged_head='e' * 40,
                                     evidence=copy.deepcopy(good['state_evidence']))]
        self.document['policy']['synthetic'] = False
        self.document['events'] = [dict(id='owner-control', kind='snapshot', data=good)]
        result = self.run_cli(self.document)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(json.loads(result.stdout)['results'][0]['eligible'])

    def test_fixed_time_policy_and_input_hash(self) -> None:
        first = json.loads(self.run_cli(self.document).stdout)
        second = json.loads(self.run_cli(self.document, 'other').stdout)
        self.assertEqual(first, second)
        self.assertEqual(first['input_sha256'], replay.digest(self.document))
        self.document['now'] = 201
        rejected = self.run_cli(self.document)
        self.assertEqual(rejected.returncode, 2)
        self.assertIn('mismatch', rejected.stderr)
        self.assertEqual(len(json.loads(self.run_cli(self.document, 'expired').stdout)['operations']), 0)

    def test_collision_stale_failure_removal_after_reentry(self) -> None:
        doc = json.loads((FIXTURES / 'collision-replay.json').read_text())
        result = self.run_cli(doc)
        self.assertEqual(result.returncode, 0, result.stderr)
        out = json.loads(result.stdout)
        self.assertEqual(len(out['operations']), 4)
        ops = {op['identity']['group']: op for op in out['operations'] if op['identity']['stage'] == 'queued_finality'}
        old, new = [e['data']['identity']['group'] for e in doc['events'] if e['kind'] == 'snapshot' and e['data']['identity']['stage'] == 'queued_finality']
        self.assertIn(ops[old]['state'], {'failed', 'removed'})
        self.assertFalse(ops[old]['currently_eligible'])
        self.assertEqual(ops[new]['state'], 'acknowledged')
        self.assertTrue(ops[new]['currently_eligible'])

    def test_duplicate_lost_ack_and_reconciliation_never_spend_another_attempt(self) -> None:
        event = self.document['events'][0]
        receipt = dict(id='lost', kind='receipt', data=dict(identity=self.positive['identity'], outcome='unknown'))
        newer = copy.deepcopy(event)
        newer['id'] = 'reconciled-snapshot'
        newer['data']['revision'] = 2
        self.document['events'] = [event, event, receipt, newer, receipt]
        out = json.loads(self.run_cli(self.document).stdout)
        self.assertEqual(len(out['operations']), 1)
        self.assertEqual(out['operations'][0]['state'], 'unknown')
        ack = copy.deepcopy(receipt)
        ack['id'] = 'reconciled-ack'
        ack['data']['outcome'] = 'acknowledged'
        self.document['events'].append(ack)
        out = json.loads(self.run_cli(self.document).stdout)
        self.assertEqual(len(out['operations']), 1)
        self.assertEqual(out['operations'][0]['state'], 'acknowledged')

    def test_current_hold_revocation_and_out_of_order_snapshot(self) -> None:
        event = self.document['events'][0]
        held = copy.deepcopy(event)
        held['id'] = 'hold'
        held['data']['revision'] = 3
        held['data']['holds'] = ['owner']
        held['data']['authorization']['approved'] = False
        self.document['events'] = [event, held, dict(**{**event, 'id': 'late-old'})]
        out = json.loads(self.run_cli(self.document).stdout)
        self.assertFalse(out['operations'][0]['currently_eligible'])
        self.assertEqual(out['results'][-1]['status'], 'stale_or_duplicate')
        self.document['events'] = [held, event]
        out = json.loads(self.run_cli(self.document, 'reverse').stdout)
        self.assertEqual(out['operations'], [])

    def test_conflicting_duplicates_and_revisions_roll_back(self) -> None:
        first = self.document['events'][0]
        changed = copy.deepcopy(first)
        changed['data']['holds'] = ['owner']
        self.document['events'] = [first, changed]
        self.assertEqual(self.run_cli(self.document).returncode, 2)
        changed['id'] = 'different-id-same-revision'
        self.assertEqual(self.run_cli(self.document).returncode, 2)
        with sqlite3.connect(self.path / 'db') as db:
            self.assertEqual(db.execute('SELECT count(*) FROM inbox').fetchone()[0], 1)
            self.assertEqual(db.execute('SELECT count(*) FROM operations').fetchone()[0], 1)

    def test_crash_restart_at_every_transactional_event_boundary(self) -> None:
        document = json.loads((FIXTURES / 'collision-replay.json').read_text())
        expected = json.loads(self.run_cli(document, 'expected').stdout)
        for count in range(len(document['events'])):
            for crash, code in [('before_commit', 71), ('after_commit', 72)]:
                with self.subTest(event=count, boundary=crash):
                    name = f'{count}-{crash}'
                    prefix = {**document, 'events': document['events'][:count]}
                    self.assertEqual(self.run_cli(prefix, name).returncode, 0)
                    next_event = {**document, 'events': [document['events'][count]]}
                    self.assertEqual(self.run_cli(next_event, name, crash).returncode, code)
                    restarted = self.run_cli(document, name)
                    self.assertEqual(restarted.returncode, 0, restarted.stderr)
                    self.assertEqual(json.loads(restarted.stdout), expected)

    def test_unmatched_receipt_does_not_create_intent(self) -> None:
        self.document['events'] = [dict(id='unmatched', kind='receipt', data=dict(identity=self.positive['identity'], outcome='unknown'))]
        out = json.loads(self.run_cli(self.document).stdout)
        self.assertEqual(out['operations'], [])
        self.assertEqual(out['results'][0]['status'], 'unmatched_receipt')

    def test_receipt_before_snapshot_is_reconciled_without_a_fresh_attempt(self) -> None:
        receipt = dict(id='early', kind='receipt', data=dict(identity=self.positive['identity'], outcome='unknown'))
        self.document['events'] = [receipt, self.document['events'][0]]
        out = json.loads(self.run_cli(self.document).stdout)
        self.assertEqual(len(out['operations']), 1)
        self.assertEqual(out['operations'][0]['state'], 'unknown')
        self.assertFalse(out['operations'][0]['simulated_actionable'])
        receipt['data']['outcome'] = 'failed'
        out = json.loads(self.run_cli(self.document, 'failed-early').stdout)
        self.assertEqual(out['operations'][0]['state'], 'failed')
        self.assertFalse(out['operations'][0]['simulated_actionable'])

    def test_full_window_report_reproduces_committed_outputs_and_denominators(self) -> None:
        from integration_replay_report import report
        evidence = json.loads((FIXTURES / 'public-evidence.json').read_text())
        destination = self.path / 'report'
        summary = report(evidence, destination)
        for file in destination.iterdir():
            self.assertEqual(file.read_bytes(), (FIXTURES / 'results' / file.name).read_bytes(), file.name)
        self.assertEqual([w['counts']['merge'] for w in summary['windows']], [58, 23])
        self.assertEqual([w['counts']['create'] for w in summary['windows']], [42, 23])
        self.assertEqual([len(w['initial_open']) for w in summary['windows']], [25, 9])
        self.assertEqual([len(w['final_open']) for w in summary['windows']], [9, 8])
        self.assertTrue(all(w['inventory_equation_holds'] for w in summary['windows']))
        self.assertEqual(sum(w['historical_admission_observations'] for w in summary['windows']), 160)
        self.assertEqual(sum(w['simulated_admissions'] for w in summary['windows']), 0)
        self.assertTrue(all(not w['policy_replay_complete'] for w in summary['windows']))

    def test_historical_operations_cannot_supply_permissions(self) -> None:
        row = dict(repo='Rusty-Mill/rusty_mill', pr=2255, at=200, operation='enqueue', source='github:timeline/2255', snapshot=None)
        self.document['events'] = []
        self.document['historical'] = [row, {**row, 'snapshot': json.loads((FIXTURES / 'pre-enqueue-replay.json').read_text())['events'][0]['data'], 'pr': 1}]
        out = json.loads(self.run_cli(self.document).stdout)
        self.assertEqual(out['operations'], [])
        self.assertTrue(all(not r['simulated_eligible'] for r in out['historical']))
        self.assertEqual(out['historical'][0]['discrepancy'], 'missing_provenance')

    def test_refuses_unrelated_database_and_malformed_input(self) -> None:
        with sqlite3.connect(self.path / 'unrelated') as db:
            db.execute('CREATE TABLE production (value TEXT)')
        rejected = self.run_cli(self.document, 'unrelated')
        self.assertEqual(rejected.returncode, 2)
        with sqlite3.connect(self.path / 'unrelated') as db:
            self.assertEqual(db.execute("SELECT name FROM sqlite_master WHERE type='table'").fetchall(), [('production',)])
        self.document['extra'] = 'invalid'
        self.assertEqual(self.run_cli(self.document).returncode, 2)

    def test_offline_entry_has_no_network_or_process_adapter(self) -> None:
        tree = ast.parse(ENTRY.read_text())
        imports = {n.names[0].name.split('.')[0] for n in ast.walk(tree) if isinstance(n, ast.Import)}
        self.assertFalse(imports & {'socket', 'urllib', 'requests', 'http', 'subprocess'})


if __name__ == '__main__':
    unittest.main()
