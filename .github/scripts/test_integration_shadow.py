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

    def run_cli(self, observations: list | None = None, *, at: int = 200, labels: bool | Path = False,
                crash: str | None = None, code: int = 0) -> dict | subprocess.CompletedProcess:
        args = [sys.executable,str(CLI),'--db',str(self.db),'--at',str(at)]
        if observations is not None:
            data=copy.deepcopy(self.fixture)
            data['observations']=observations
            file=self.path/'input.json';file.write_text(json.dumps(data))
            args += ['--input',str(file)]
        if labels:
            args += ['--labels',str(labels if isinstance(labels,Path) else FIXTURES/'labels.json')]
        if crash:
            args += ['--crash-at',crash]
        result=subprocess.run(args,text=True,capture_output=True)
        self.assertEqual(result.returncode,code,result.stderr)
        return json.loads(result.stdout) if code==0 else result

    def one(self) -> dict:
        return copy.deepcopy(self.fixture['observations'][0])

    def test_labeled_corpus(self) -> None:
        result=self.run_cli(self.fixture['observations'],labels=True)
        self.assertEqual(result['cumulative_labeled_cases'],34)
        self.assertEqual(result['current_unlabeled'],0)
        self.assertEqual(result['current_differences'],[])
        self.assertEqual(result['current_false_admissions'],0)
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
        self.assertEqual(expired['current_unlabeled'],34)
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
                    self.assertEqual(db.execute('SELECT count(*) FROM comparisons').fetchone()[0],0 if code==71 else 34)
                    self.assertEqual(db.execute('SELECT count(*) FROM labeled_cases').fetchone()[0],0 if code==71 else 34)
                recovered=self.run_cli(self.fixture['observations'],labels=True)
                self.assertEqual(recovered['counts']['receipts'],34)
                self.assertEqual(recovered['counts']['intents'],16)
                self.assertEqual(recovered['current_false_admissions'],0)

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
            self.assertEqual(result['counts']['conflicts'],2 if same_id else 1)
            self.assertEqual(self.run_cli()['current'],result['current'])
            self.assertEqual(result['counts']['intents'],1)

    def test_delivery_reused_for_different_pr_reports_both_blocked(self) -> None:
        old=self.one();self.run_cli([old])
        valid=copy.deepcopy(self.fixture['observations'][1])
        other=copy.deepcopy(valid);other['id']=old['id']
        other['snapshot']['holds']=['unaccepted']
        result=self.run_cli([other])
        self.assertEqual([r['pr'] for r in result['current']],[1])
        self.assertFalse(any(r['would_admit'] for r in result['current']))
        self.assertEqual([r['pr'] for r in result['quarantined_prs']],[1,2])
        with sqlite3.connect(self.db) as db:
            self.assertIsNone(db.execute('SELECT hash FROM revision_bindings WHERE pr=2').fetchone())
            self.assertEqual(db.execute('SELECT count(*) FROM ci_runs').fetchone()[0],1)
        recovered=self.run_cli([valid])
        self.assertEqual([r['pr'] for r in recovered['current']],[1,2])
        self.assertEqual(recovered['current'][1]['snapshot_hash'],core.digest(valid['snapshot']))
        self.assertFalse(recovered['current'][1]['would_admit'])
        self.assertEqual(recovered['counts']['conflicts'],1)
        self.assertEqual(self.run_cli([other,valid]),recovered)

    def test_backdated_revision_cannot_reserve_binding_or_publish_run(self) -> None:
        current=self.one();self.run_cli([current])
        valid=copy.deepcopy(current)
        valid.update(id='revision-two',observed_at=201)
        valid['snapshot']['revision']=2
        invalid=copy.deepcopy(valid)
        invalid.update(id='backdated',observed_at=199)
        invalid['snapshot']['holds']=['unaccepted']
        invalid['snapshot']['checks'][0]['run_id']+=1
        blocked=self.run_cli([invalid],at=201)
        self.assertEqual(blocked['current'][0]['delivery_id'],current['id'])
        self.assertFalse(blocked['current'][0]['would_admit'])
        with sqlite3.connect(self.db) as db:
            self.assertIsNone(db.execute('SELECT hash FROM revision_bindings WHERE revision=2').fetchone())
            self.assertEqual(db.execute('SELECT count(*) FROM ci_runs').fetchone()[0],1)
        accepted=self.run_cli([valid],at=201)
        self.assertEqual(accepted['current'][0]['delivery_id'],valid['id'])
        self.assertFalse(accepted['current'][0]['would_admit'])
        self.assertEqual(accepted['counts']['conflicts'],1)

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
        old=self.one();old['snapshot']['revision']=2;self.run_cli([old])
        other=copy.deepcopy(old);other['id']='late'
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
            for table in ['deliveries','snapshots','receipts','labels','comparisons']:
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

    def authored_label(self, observation: dict, at: int, expected: bool,
                       context: dict | None = None) -> Path:
        """Test expectations chosen from planned facts, before invoking the CLI."""
        label=copy.deepcopy(json.loads((FIXTURES/'labels.json').read_text())['labels'][0])
        label.update(snapshot_hash=core.digest(observation['snapshot']),observation_hash=core.digest(observation),
                     at=at,captured_at=at,
                     expected_would_admit=expected,rationale='authored regression expectation')
        if context is not None: label['evidence_context']=context
        file=self.path/'label.json'
        file.write_text(json.dumps(dict(version=shadow.VERSION,labels=[label])))
        return file

    def test_label_cannot_follow_a_refresh_or_an_equivalent_delivery(self) -> None:
        original=self.one()
        label=self.authored_label(original,200,True)
        first=self.run_cli([original],labels=label)
        delivery=copy.deepcopy(original)
        delivery['id']='equivalent-delivery'
        repeated=self.run_cli([delivery],labels=label)
        self.assertEqual(repeated['current'],first['current'])
        wrong=self.authored_label(delivery,200,True)
        rejected=self.run_cli(labels=wrong,code=2)
        self.assertIn('stale or mismatched snapshot/observation',rejected.stderr)

        refresh=copy.deepcopy(original)
        refresh['id']='refresh'
        refresh['snapshot']['revision']=2
        result=self.run_cli([refresh])
        receipt=result['current'][0]
        self.assertEqual(receipt['delivery_id'],'refresh')
        self.assertEqual(receipt['observed_at'],refresh['observed_at'])
        self.assertEqual(receipt['observation_hash'],core.digest(refresh))
        self.assertEqual(result['cumulative_labeled_cases'],1)
        self.assertEqual(result['current_unlabeled'],1)
        stale=self.authored_label(original,200,True)
        self.assertIn('stale or mismatched',self.run_cli(labels=stale,code=2).stderr)
        exact=self.authored_label(refresh,200,True)
        label_hash=core.digest(json.loads(exact.read_text())['labels'][0])
        matched=self.run_cli(labels=exact)
        self.assertEqual(matched['current_comparisons'][0]['label_hash'],label_hash)
        self.assertEqual(matched['current_comparisons'][0]['receipt'],receipt['id'])
        self.assertEqual(matched['cumulative_comparisons'],2)
        self.assertEqual(matched['cumulative_labeled_cases'],1)
        self.assertEqual(self.run_cli(),matched)

    def test_rejects_wrong_label_version_policy_time_snapshot_and_new_context(self) -> None:
        row=self.one()
        baseline=self.run_cli([row])
        for field,value,error in [
            ('core_version',core.VERSION+1,'evaluator version'),
            ('policy_hash','different-policy','policy'),
            ('at',201,'time mismatch'),
            ('captured_at',199,'predates its source observation'),
            ('snapshot_hash','different-snapshot','mismatched snapshot'),
            ('evidence_context',dict(run_bindings={},integrity_holds=[]),'mismatched evidence context'),
        ]:
            with self.subTest(field=field):
                path=self.authored_label(row,200,True)
                document=json.loads(path.read_text())
                document['labels'][0][field]=value
                path.write_text(json.dumps(document))
                self.assertIn(error,self.run_cli(labels=path,code=2).stderr)
                self.assertEqual(self.run_cli(),baseline)

    def test_superseded_revision_contradiction_discovered_after_restart(self) -> None:
        for seen_before_latest in [True,False]:
            with self.subTest(seen_before_latest=seen_before_latest):
                self.db=self.path/(str(seen_before_latest)+'-revision.db')
                old=self.one();new=copy.deepcopy(old)
                new['id']='current';new['snapshot']['revision']=2
                if seen_before_latest: self.run_cli([old])
                first=self.run_cli([new])
                if not seen_before_latest: self.run_cli([old])
                # Each CLI starts a new process and opens the persisted database.
                other=copy.deepcopy(old);other['id']='late-conflict'
                other['snapshot']['holds']=['historical-owner-hold']
                result=self.run_cli([other])
                self.assertEqual(result['current'][0]['snapshot_hash'],first['current'][0]['snapshot_hash'])
                self.assertFalse(result['current'][0]['would_admit'])
                self.assertEqual(result['current'][0]['integrity_holds'],['contradictory_observation'])
                self.assertEqual(self.run_cli()['current'],result['current'])
                with sqlite3.connect(self.db) as db:
                    bound=db.execute('SELECT hash FROM revision_bindings WHERE pr=1 AND revision=1').fetchone()[0]
                    self.assertEqual(bound,core.digest(old['snapshot']))
                    self.assertEqual(db.execute('SELECT revision FROM latest WHERE pr=1').fetchone()[0],2)
                    self.assertEqual(db.execute('SELECT count(*) FROM intents').fetchone()[0],1)
                    stored=json.loads(db.execute('SELECT body FROM receipts WHERE id=?',(first['current'][0]['id'],)).fetchone()[0])
                    self.assertTrue(stored['would_admit'])

    def test_thirty_repeat_polls_count_one_material_case_then_hold_and_expiry(self) -> None:
        keys,hashes=set(),set()
        for i in range(30):
            row=self.one();row['id']=f'poll-{i}';row['observed_at']=100+i
            row['snapshot']['revision']=i+1
            # Source polls refresh clocks but do not change effective policy facts.
            for evidence in [row['snapshot']['state_evidence'],row['snapshot']['review']['evidence'],
                             row['snapshot']['checks'][0]['evidence']]:
                evidence.update(observed_at=100+i,expires_at=1000+i)
            row['snapshot']['authorization']['evidence'].update(observed_at=100+i,expires_at=200)
            label=self.authored_label(row,100+i,True)
            result=self.run_cli([row],at=100+i,labels=label)
            self.assertEqual(result['cumulative_labeled_cases'],1)
            self.assertEqual(result['current_labeled_cases'],1)
            self.assertEqual(result['current_differences'],[])
            keys.add(result['current'][0]['case_key']);hashes.add(result['current'][0]['snapshot_hash'])
        self.assertEqual(len(keys),1)
        self.assertEqual(len(hashes),30)  # Preserve all original provenance.
        self.assertEqual(result['counts']['labels'],30)
        self.assertEqual(result['counts']['intents'],1)
        # No source event: the known authorization expires at time 200.
        label=self.authored_label(row,200,False)
        expired=self.run_cli(at=200,labels=label)
        self.assertEqual(expired['cumulative_labeled_cases'],2)
        self.assertNotEqual(expired['current'][0]['case_key'],next(iter(keys)))
        self.assertEqual(expired['counts']['deliveries'],30)
        self.assertFalse(expired['current'][0]['would_admit'])
        # A genuinely new hold produces a third case, also across a process restart.
        row['id']='owner-hold';row['observed_at']=201;row['snapshot']['revision']=31
        row['snapshot']['holds']=['owner']
        held=self.run_cli([row],at=201,labels=self.authored_label(row,201,False))
        self.assertEqual(held['cumulative_labeled_cases'],3)
        again=self.run_cli(at=202,labels=self.authored_label(row,202,False))
        self.assertEqual(again['cumulative_labeled_cases'],3)
        self.assertEqual(again['counts']['intents'],1)
        self.assertEqual(again['current_differences'],[])

    def test_review_and_authorization_changes_count_even_when_already_blocked(self) -> None:
        row=self.one()
        context=dict(run_bindings={},integrity_holds=[])
        row['snapshot']['holds']=['owner']
        first=self.run_cli([row],at=201,labels=self.authored_label(row,201,False,context))
        self.assertEqual(first['cumulative_labeled_cases'],1)
        for revision,attestation in enumerate(['review','authorization'],2):
            row['id']=f'revoked-{attestation}'
            row['snapshot']['revision']=revision
            row['snapshot'][attestation]['approved']=False
            result=self.run_cli([row],at=201,labels=self.authored_label(row,201,False,context))
            self.assertEqual(result['current'][0]['reasons'],first['current'][0]['reasons'])
            self.assertEqual(result['cumulative_labeled_cases'],revision)
            self.assertEqual(result['cumulative_differences'],[])

    def test_label_cannot_follow_changed_quarantine_context(self) -> None:
        row=self.one();label=self.authored_label(row,200,True)
        first=self.run_cli([row],labels=label)
        other=copy.deepcopy(row);other['id']='conflict';other['snapshot']['holds']=['owner']
        changed=self.run_cli([other],labels=label)
        self.assertEqual(changed['current'][0]['snapshot_hash'],first['current'][0]['snapshot_hash'])
        self.assertNotEqual(changed['current'][0]['context_hash'],first['current'][0]['context_hash'])
        self.assertEqual(changed['current_comparisons'],[])
        self.assertEqual(changed['current_unlabeled'],1)
        self.assertEqual(len(changed['current_label_context_mismatches']),1)
        self.assertEqual(changed['cumulative_labeled_cases'],1)
        self.assertEqual(changed['counts']['labels'],1)
        self.assertEqual(self.run_cli(labels=label),changed)
        with sqlite3.connect(self.db) as db:
            saved=json.loads(db.execute('SELECT body FROM labels').fetchone()[0])
            self.assertEqual(saved['evidence_context'],first['current'][0]['evidence_context'])
            with self.assertRaises(sqlite3.IntegrityError): db.execute('DELETE FROM context_mismatches')
            with self.assertRaises(sqlite3.IntegrityError): db.execute('UPDATE revision_bindings SET hash=hash')
        blocked_context=copy.deepcopy(first['current'][0]['evidence_context'])
        blocked_context['integrity_holds']=['contradictory_observation']
        clean=self.run_cli(labels=self.authored_label(row,200,False,blocked_context))
        self.assertEqual(clean['current_differences'],[])
        self.assertEqual(clean['current_label_context_mismatches'],[])
        self.assertEqual(clean['current_unlabeled'],0)
        self.assertEqual(clean['cumulative_label_context_mismatches'],changed['cumulative_label_context_mismatches'])
        self.assertEqual(clean['cumulative_labeled_cases'],2)

    def test_label_cannot_follow_changed_ci_context_without_quarantine(self) -> None:
        row=self.one();row['snapshot']['revision']=2
        label=self.authored_label(row,200,True)
        first=self.run_cli([row],labels=label)
        other=copy.deepcopy(row);other['id']='late-ci-conflict';other['snapshot']['revision']=1
        other['snapshot']['identity']['base']='d'*40
        for evidence in [other['snapshot']['state_evidence'],other['snapshot']['review']['evidence'],
                         other['snapshot']['authorization']['evidence'],other['snapshot']['checks'][0]['evidence']]:
            evidence['scope']['base']='d'*40
        other['snapshot']['checks'][0]['base']='d'*40
        changed=self.run_cli([other],labels=label)
        self.assertEqual(changed['current'][0]['snapshot_hash'],first['current'][0]['snapshot_hash'])
        self.assertEqual(changed['current'][0]['integrity_holds'],[])
        self.assertIn('ci_run_identity_reuse',changed['current'][0]['reasons'])
        self.assertNotEqual(changed['current'][0]['context_hash'],first['current'][0]['context_hash'])
        self.assertEqual(changed['current_comparisons'],[])
        self.assertEqual(changed['current_unlabeled'],1)
        self.assertEqual(len(changed['current_label_context_mismatches']),1)
        self.assertEqual(self.run_cli(labels=label),changed)

    def test_unrelated_registry_change_preserves_label_context(self) -> None:
        row=self.one();label=self.authored_label(row,200,True)
        first=self.run_cli([row],labels=label)
        second=self.run_cli([copy.deepcopy(self.fixture['observations'][1])])
        self.assertEqual(second['current'][0]['context_hash'],first['current'][0]['context_hash'])
        self.assertEqual(second['current_labeled_cases'],1)
        self.assertEqual(second['cumulative_labeled_cases'],1)
        self.assertEqual(second['current_label_context_mismatches'],[])

    def test_cumulative_discrepancy_survives_restart_and_clean_unlabeled_poll(self) -> None:
        row=self.one()
        # Deliberately disagree with the positive control to test audit retention.
        # This disposable test is separate from the zero-discrepancy corpus.
        first=self.run_cli([row],labels=self.authored_label(row,200,False))
        original=first['current'][0]['id']
        self.assertEqual(first['current_false_admissions'],1)
        self.assertEqual(first['cumulative_false_admissions'],1)
        self.assertEqual(first['cumulative_differences'][0]['receipt'],original)
        expired=self.run_cli(at=201)
        self.assertEqual(expired['current_false_admissions'],0)
        self.assertEqual(expired['current_differences'],[])
        self.assertEqual(expired['current_unlabeled'],1)
        self.assertEqual(expired['cumulative_false_admissions'],1)
        self.assertEqual(expired['cumulative_differences'],first['cumulative_differences'])
        # A different, correctly labeled blocked snapshot must not clear history.
        row['id']='later-hold';row['observed_at']=201;row['snapshot']['revision']=2
        row['snapshot']['holds']=['owner']
        empty_context=dict(run_bindings={},integrity_holds=[])
        label=self.authored_label(row,201,False,empty_context)
        clean=self.run_cli([row],at=201,labels=label)
        self.assertEqual(clean['current_differences'],[])
        self.assertEqual(clean['current_unlabeled'],0)
        self.assertEqual(clean['current_false_admissions'],0)
        self.assertEqual(clean['cumulative_comparisons'],2)
        self.assertEqual(clean['cumulative_labeled_cases'],2)
        self.assertEqual(clean['cumulative_false_admissions'],1)
        self.assertEqual(clean['cumulative_false_admission_cases'],1)
        self.assertEqual(clean['cumulative_differences'][0]['receipt'],original)
        self.assertEqual(self.run_cli(at=201),clean)
        with sqlite3.connect(self.db) as db:
            stored=json.loads(db.execute('SELECT body FROM comparisons WHERE receipt_id=?',(original,)).fetchone()[0])
            self.assertEqual(stored,first['cumulative_differences'][0])

    def test_finality_reordering_counts_one_case_across_restart_and_preserves_changes(self) -> None:
        row=copy.deepcopy(self.fixture['observations'][14])
        context=copy.deepcopy(json.loads((FIXTURES/'labels.json').read_text())['labels'][14]['evidence_context'])
        row['snapshot']['dependencies']=[
            dict(pr=9001,required_head='a'*40,merged_head='a'*40,
                 evidence=copy.deepcopy(row['snapshot']['state_evidence'])),
            dict(pr=9002,required_head='d'*40,merged_head='d'*40,
                 evidence=copy.deepcopy(row['snapshot']['state_evidence'])),
        ]
        self.assertEqual({c['event'] for c in row['snapshot']['checks']},{'pull_request','merge_group'})
        original=copy.deepcopy(row)
        first=self.run_cli([row],labels=self.authored_label(row,200,True,context))
        self.assertTrue(first['current'][0]['would_finalize'])
        row['id']='reordered';row['snapshot']['revision']+=1
        row['snapshot']['dependencies'].reverse();row['snapshot']['checks'].reverse()
        # A second process reopens the same durable database with a reordered poll.
        second=self.run_cli([row],labels=self.authored_label(row,200,True,context))
        self.assertTrue(second['current'][0]['would_finalize'])
        self.assertEqual(second['cumulative_labeled_cases'],1)
        self.assertEqual(second['current'][0]['case_key'],first['current'][0]['case_key'])
        self.assertNotEqual(second['current'][0]['snapshot_hash'],first['current'][0]['snapshot_hash'])
        self.assertEqual(second['counts']['labels'],2)
        self.assertEqual(second['counts']['intents'],1)
        with sqlite3.connect(self.db) as db:
            for source in [original,row]:
                hash_value=core.digest(source['snapshot'])
                saved=json.loads(db.execute('SELECT body FROM snapshots WHERE hash=?',(hash_value,)).fetchone()[0])
                self.assertEqual(saved,source['snapshot'])
                label=json.loads(db.execute('SELECT body FROM labels WHERE observation_hash=?',(core.digest(source),)).fetchone()[0])
                self.assertEqual(label['snapshot_hash'],hash_value)
        # Canonicalization must retain ordered first-parent/head identity facts.
        policy=core.record(core.Policy,self.fixture['policy'])
        parents=original['snapshot']['identity']['parents']
        self.assertEqual(shadow.material_snapshot(core.snapshot(original['snapshot']),policy,200)['identity']['parents'],parents)
        reversed_parents=copy.deepcopy(original['snapshot'])
        reversed_parents['identity']['parents'].reverse()
        self.assertNotEqual(shadow.material_snapshot(core.snapshot(reversed_parents),policy,200)['identity']['parents'],parents)
        # Material facts remain distinct even while every gate stays green.
        satisfied=copy.deepcopy(row);satisfied['id']='changed-satisfied-prerequisite'
        satisfied['snapshot']['revision']=row['snapshot']['revision']+1
        satisfied['snapshot']['dependencies'][0].update(required_head='e'*40,merged_head='e'*40)
        changed=self.run_cli([satisfied],labels=self.authored_label(satisfied,200,True,context))
        self.assertTrue(changed['current'][0]['would_finalize'])
        self.assertEqual(changed['cumulative_labeled_cases'],2)
        self.assertNotEqual(changed['current'][0]['case_key'],first['current'][0]['case_key'])
        green=copy.deepcopy(satisfied);green['id']='changed-successful-check'
        green['snapshot']['revision']=satisfied['snapshot']['revision']+1
        changed_context=copy.deepcopy(context)
        for check in green['snapshot']['checks']:
            if check['event']=='merge_group':
                old_run=str(check['run_id']);check['run_id']+=10000000
                changed_context['run_bindings'][str(check['run_id'])]=changed_context['run_bindings'].pop(old_run)
        changed_ci=self.run_cli([green],labels=self.authored_label(green,200,True,changed_context))
        self.assertTrue(changed_ci['current'][0]['would_finalize'])
        self.assertEqual(changed_ci['cumulative_labeled_cases'],3)
        self.assertNotEqual(changed_ci['current'][0]['case_key'],changed['current'][0]['case_key'])
        # A changed prerequisite creates a genuinely distinct, blocked case.
        bad_dependency=copy.deepcopy(row);bad_dependency['id']='changed-prerequisite'
        bad_dependency['snapshot']['revision']=green['snapshot']['revision']+1
        bad_dependency['snapshot']['dependencies'][0]['merged_head']='e'*40
        blocked=self.run_cli([bad_dependency],labels=self.authored_label(bad_dependency,200,False,context))
        self.assertFalse(blocked['current'][0]['would_admit'])
        self.assertEqual(blocked['cumulative_labeled_cases'],4)
        self.assertNotEqual(blocked['current'][0]['case_key'],first['current'][0]['case_key'])
        # Restore satisfied dependencies but change a required group check result.
        bad_check=copy.deepcopy(row);bad_check['id']='changed-check';bad_check['snapshot']['revision']=bad_dependency['snapshot']['revision']+1
        for check in bad_check['snapshot']['checks']:
            if check['event']=='merge_group': check['conclusion']='failure'
        failed=self.run_cli([bad_check],labels=self.authored_label(bad_check,200,False,context))
        self.assertFalse(failed['current'][0]['would_admit'])
        self.assertEqual(failed['cumulative_labeled_cases'],5)
        self.assertNotEqual(failed['current'][0]['case_key'],blocked['current'][0]['case_key'])
        self.assertEqual(failed['cumulative_differences'],[])
        self.assertEqual(failed['cumulative_false_admissions'],0)

    def test_hold_and_blocker_order_does_not_inflate_material_cases(self) -> None:
        row=self.one()
        row['snapshot']['holds']=['maintenance','owner']
        row['snapshot']['blockers']=['prerequisite','review']
        first=self.run_cli([row],labels=self.authored_label(row,200,False))
        row['id']='reordered-holds';row['snapshot']['revision']=2
        row['snapshot']['holds'].reverse();row['snapshot']['blockers'].reverse()
        second=self.run_cli([row],labels=self.authored_label(row,200,False))
        self.assertEqual(second['cumulative_labeled_cases'],1)
        self.assertEqual(second['current'][0]['case_key'],first['current'][0]['case_key'])
        self.assertNotEqual(second['current'][0]['snapshot_hash'],first['current'][0]['snapshot_hash'])
        self.assertFalse(second['current'][0]['would_admit'])
        self.assertEqual(second['cumulative_differences'],[])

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
