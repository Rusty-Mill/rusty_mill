"""Exercise the intended file CLI with disposable storage, including process failure."""
import copy
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest

import integration_replay as core
import integration_shadow as shadow

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT/'docs/integration-shadow'
CLI = ROOT/'.github/scripts/integration_shadow.py'


class ShadowTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path = Path(self.tmp.name)
        self.db = self.path/'shadow.db'
        self.fixture = json.loads((FIXTURES/'observations.json').read_text())

    def run_cli(self, observations: list | None = None, *, at: int = 200, labels: bool = False,
                crash: str | None = None, code: int = 0) -> dict | subprocess.CompletedProcess:
        args = [sys.executable,str(CLI),'--db',str(self.db),'--at',str(at)]
        if observations is not None:
            data=copy.deepcopy(self.fixture)
            data['observations']=observations
            file=self.path/'input.json';file.write_text(json.dumps(data))
            args += ['--input',str(file)]
        if labels:
            args += ['--labels',str(FIXTURES/'labels.json')]
        if crash:
            args += ['--crash-at',crash]
        result=subprocess.run(args,text=True,capture_output=True)
        self.assertEqual(result.returncode,code,result.stderr)
        return json.loads(result.stdout) if code==0 else result

    def one(self) -> dict:
        return copy.deepcopy(self.fixture['observations'][0])

    def test_labeled_corpus(self) -> None:
        result=self.run_cli(self.fixture['observations'],labels=True)
        self.assertEqual(result['labeled_distinct_snapshots'],34)
        self.assertEqual(result['unlabeled'],0)
        self.assertEqual(result['differences'],[])
        self.assertEqual(result['false_admissions'],0)
        self.assertEqual(sum(r['would_enqueue'] for r in result['current']),12)
        self.assertEqual(sum(r['would_finalize'] for r in result['current']),4)
        for r in result['current'][16:]:
            self.assertFalse(r['would_admit'],r)
            self.assertTrue(r['reasons'])

    def test_duplicate_delivery_labels_and_lost_ack_are_idempotent(self) -> None:
        first=self.run_cli(self.fixture['observations'],labels=True)
        again=self.run_cli(self.fixture['observations'],labels=True)
        self.assertEqual(first,again)

    def test_restart_expiry_without_new_event_preserves_receipts(self) -> None:
        first=self.run_cli(self.fixture['observations'],labels=True)
        expired=self.run_cli(at=201)
        self.assertFalse(any(r['would_admit'] for r in expired['current']))
        self.assertEqual(expired['counts']['intents'],16)
        self.assertEqual(expired['counts']['labels'],34)
        self.assertEqual(expired['unlabeled'],34)
        with sqlite3.connect(self.db) as db:
            for receipt in first['current']:
                stored=json.loads(db.execute('SELECT body FROM receipts WHERE id=?',(receipt['id'],)).fetchone()[0])
                self.assertEqual(stored,{k:v for k,v in receipt.items() if k!='id'})
        later=self.run_cli(at=200+6*86400)
        self.assertFalse(any(r['would_admit'] for r in later['current']))
        self.run_cli(at=200,code=2)

    def test_crashes_at_both_transaction_boundaries(self) -> None:
        for point,code in [('before_commit',71),('after_commit',72)]:
            with self.subTest(point=point):
                self.db=self.path/(point+'.db')
                self.run_cli(self.fixture['observations'],labels=True,crash=point,code=code)
                with sqlite3.connect(self.db) as db:
                    count=db.execute('SELECT count(*) FROM deliveries').fetchone()[0]
                    self.assertEqual(count,0 if code==71 else 34)
                    self.assertEqual(db.execute('SELECT count(*) FROM ci_runs').fetchone()[0]==0,code==71)
                recovered=self.run_cli(self.fixture['observations'],labels=True)
                self.assertEqual(recovered['counts']['receipts'],34)
                self.assertEqual(recovered['counts']['intents'],16)
                self.assertEqual(recovered['false_admissions'],0)

    def test_late_delivery_cannot_revoke_newer_revocation(self) -> None:
        old=self.one();new=copy.deepcopy(old)
        new['id']='revocation';new['snapshot']['revision']=2
        new['snapshot']['authorization']['approved']=False
        self.run_cli([new])
        late=self.run_cli([old])
        self.assertFalse(late['current'][0]['would_admit'])
        self.assertEqual(late['counts']['intents'],0)

    def test_conflicting_delivery_or_revision_is_quarantined_across_restart(self) -> None:
        for same_id in [True,False]:
            self.db=self.path/(str(same_id)+'.db')
            old=self.one();self.run_cli([old])
            other=copy.deepcopy(old);other['snapshot']['holds']=['owner']
            if not same_id: other['id']='different-delivery'
            result=self.run_cli([other])
            self.assertFalse(result['current'][0]['would_admit'])
            self.assertEqual(result['current'][0]['integrity_holds'],['contradictory_observation'])
            self.assertEqual(result['counts']['conflicts'],1)
            self.assertEqual(self.run_cli()['current'],result['current'])
            self.assertEqual(result['counts']['intents'],1)

    def test_delivery_reused_for_different_pr_reports_both_blocked(self) -> None:
        old=self.one();self.run_cli([old])
        other=copy.deepcopy(self.fixture['observations'][1]);other['id']=old['id']
        result=self.run_cli([other])
        self.assertEqual(len(result['current']),2)
        self.assertFalse(any(r['would_admit'] for r in result['current']))

    def test_authenticated_ci_conflict_persists_from_late_delivery(self) -> None:
        old=self.one();old['snapshot']['revision']=2
        self.run_cli([old])
        other=copy.deepcopy(old);other['id']='late';other['snapshot']['revision']=1
        other['snapshot']['checks'][0]['base']='d'*40
        other['snapshot']['identity']['base']='d'*40
        for name in ['state_evidence']:
            other['snapshot'][name]['scope']['base']='d'*40
        for name in ['review','authorization']:
            other['snapshot'][name]['evidence']['scope']['base']='d'*40
        other['snapshot']['checks'][0]['evidence']['scope']['base']='d'*40
        self.run_cli([other])
        resumed=self.run_cli()
        self.assertFalse(resumed['current'][0]['would_admit'])
        self.assertIn('ci_run_identity_reuse',resumed['current'][0]['reasons'])
        with sqlite3.connect(self.db) as db:
            self.assertEqual(db.execute('SELECT binding FROM ci_runs').fetchone()[0],'[]')

    def test_unverified_ci_cannot_poison_authenticated_binding(self) -> None:
        old=self.one();self.run_cli([old])
        other=copy.deepcopy(old);other['id']='late';other['snapshot']['revision']=0
        # Use an older addressable revision after first creating revision 2.
        old['id']='new';old['snapshot']['revision']=2;self.run_cli([old])
        other['snapshot']['revision']=1
        other['snapshot']['checks'][0]['base']='d'*40
        other['snapshot']['checks'][0]['evidence']['origin']='unknown'
        self.assertTrue(self.run_cli([other])['current'][0]['would_admit'])

    def test_embedded_intent_bindings_survive_restart_and_newer_base(self) -> None:
        newer=copy.deepcopy(self.fixture['observations'][14])
        first=self.run_cli([newer])
        self.assertTrue(first['current'][0]['would_finalize'])
        self.assertEqual(self.run_cli()['current'],first['current'])
        original=newer['snapshot']['intent_link']['intent']
        with sqlite3.connect(self.db) as db:
            for check in original['checks']:
                self.assertIsNotNone(db.execute('SELECT binding FROM ci_runs WHERE run_id=?',(check['run_id'],)).fetchone())

    def test_clock_and_future_evidence_rejected_atomically(self) -> None:
        old=self.one();old['observed_at']=201
        self.run_cli([old],code=2)
        old=self.one();old['snapshot']['review']['evidence']['observed_at']=201
        self.run_cli([old],code=2)
        with sqlite3.connect(self.db) as db:
            self.assertEqual(db.execute('SELECT count(*) FROM receipts').fetchone()[0],0)

    def test_receipts_and_labels_are_immutable(self) -> None:
        self.run_cli(self.fixture['observations'],labels=True)
        with sqlite3.connect(self.db) as db:
            for table in ['receipts','labels']:
                for sql in [f'DELETE FROM {table}',f'UPDATE {table} SET body=body']:
                    with self.assertRaises(sqlite3.IntegrityError): db.execute(sql)

    def test_conflicting_label_rolls_back(self) -> None:
        self.run_cli(self.fixture['observations'],labels=True)
        ledger=shadow.ShadowLedger(self.db,None)
        self.addCleanup(ledger.db.close)
        label=copy.deepcopy(shadow.load_labels(FIXTURES/'labels.json')[0])
        label['expected_would_admit']=False
        with self.assertRaisesRegex(ValueError,'conflicting immutable label'):
            ledger.cycle([], [label],200)
        self.assertEqual(ledger.db.execute('SELECT count(*) FROM labels').fetchone()[0],34)

    def test_refuses_phase1_database(self) -> None:
        with sqlite3.connect(self.db) as db: db.execute('CREATE TABLE operations(id TEXT)')
        self.run_cli([self.one()],code=2)

    def test_fixture_reproduction_and_phase1_manifest(self) -> None:
        before=[(FIXTURES/name).read_bytes() for name in ['observations.json','labels.json']]
        subprocess.run([sys.executable,str(FIXTURES/'build_fixtures.py')],check=True)
        self.assertEqual(before,[(FIXTURES/name).read_bytes() for name in ['observations.json','labels.json']])
        result=subprocess.run(['sha256sum','-c','docs/integration-replay/SHA256SUMS'],cwd=ROOT,capture_output=True,text=True)
        self.assertEqual(result.returncode,0,result.stdout+result.stderr)

    def test_boundary_rejects_wrong_repo_unknown_fields_and_duplicate_keys(self) -> None:
        old=self.one();old['snapshot']['identity']['repo']='Other/repo'
        self.run_cli([old],code=2)
        old=self.one();old['credential']='forbidden'
        self.run_cli([old],code=2)
        file=self.path/'duplicate.json';file.write_text('{"version":1,"version":1}')
        with self.assertRaisesRegex(ValueError,'duplicate JSON key'): shadow.read_json(file)


if __name__=='__main__':
    unittest.main()
