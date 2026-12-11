"""One-shot adapter tests use synthetic named reads and the actual disposable CLI."""
import copy
from collections.abc import Callable
import importlib.util
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest

import integration_observe as adapter
import integration_replay as core

ROOT=Path(__file__).resolve().parents[2]
FIXTURES=ROOT/'docs/integration-observe'
CLI=ROOT/'.github/scripts/integration_observe.py'
spec=importlib.util.spec_from_file_location('observer_fixtures',FIXTURES/'build_fixtures.py')
fixtures=importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixtures)


def entries(data: dict, operation: str) -> list[dict]:
    return [entry for entry in data['replies'] if entry['request']['operation']==operation]


def record(data: dict, operation: str, index: int = 0) -> dict:
    return entries(data,operation)[index]['response']['record']


def rows(data: dict, operation: str) -> list[dict]:
    stream=entries(data,operation)
    first=stream[0]['response']['items']
    # Ordinary fixture edits describe stable facts on both sides of the fence.
    for entry in stream[1:]:
        if entry['request']['page']==1:entry['response']['items']=first
    return first


def reseal(data: dict) -> None:
    private=record(data,'owner.verified_receipts')
    card=record(data,'board.card')
    private['hold_coverage']=dict(card_id=card['id'],card_revision=card['revision'],
        **{name:core.digest(sorted({str(r['id']):r for e in entries(data,'github.'+name)
                                   for r in e['response']['items']}.values(),key=lambda r:str(r['id'])))
           for name in ['timeline','reviews','threads']})
    fixtures.seal(private)
    record(data,'owner.fence').update(sequence=private['sequence'],hash=core.digest(private))


def retime(data: dict, at: int, capture_id: str) -> None:
    data['config']['capture_id']=capture_id
    for entry in data['replies']:
        entry['response'].update(observed_at=at,capture_id=capture_id)


def negatives() -> list[tuple[str,dict,int]]:
    """Every authored negative is enumerated, with no predicted label generation."""
    cases=[]
    def add(name: str, mutate: Callable[[dict],object], stage: str = 'pre_enqueue',
            newer: bool = False, at: int = 200) -> None:
        data=fixtures.capture(stage,newer);mutate(data);reseal(data)
        if name=='changed-owner-fence':record(data,'owner.fence')['sequence']=2
        cases.append((name,data,at))
    add('stale-head-review',lambda d:rows(d,'github.reviews')[0].update(head='0'*40))
    add('foreign-review',lambda d:rows(d,'github.reviews')[0].update(repository_id=999))
    add('dismissed-review',lambda d:rows(d,'github.reviews')[0].update(state='DISMISSED'))
    add('late-review-dismissal',lambda d:rows(d,'github.timeline').append(dict(id=1,event='review_dismissed',at=120,review_id=20)))
    add('author-self-review',lambda d:rows(d,'github.reviews')[0].update(actor='builder'))
    add('blocking-thread',lambda d:rows(d,'github.threads').append(dict(id=1,resolved=False,blocking=True)))
    add('changes-requested',lambda d:rows(d,'github.reviews')[0].update(state='CHANGES_REQUESTED'))
    add('expired-owner',lambda d:record(d,'owner.verified_receipts')['authorization'].update(expires_at=200))
    add('revoked-owner',lambda d:record(d,'owner.verified_receipts')['authorization'].update(revoked=True))
    add('unknown-revocation',lambda d:record(d,'owner.verified_receipts')['authorization'].update(revoked=None))
    add('incomplete-revocations',lambda d:record(d,'owner.verified_receipts').update(revocations_complete=False))
    add('untrusted-owner',lambda d:record(d,'owner.verified_receipts')['authorization'].update(issuer='stranger'))
    add('unbound-owner-head',lambda d:record(d,'owner.verified_receipts')['authorization']['operation'].update(head='0'*40))
    add('wrong-owner-action',lambda d:record(d,'owner.verified_receipts')['authorization'].update(action='deploy'))
    add('owner-hold',lambda d:record(d,'owner.verified_receipts')['holds'].append('owner-hold'))
    add('board-hold',lambda d:[e['response']['record']['holds'].append('explicit-hold') for e in entries(d,'board.card')])
    add('incomplete-board-holds',lambda d:[e['response']['record'].update(holds_complete=False) for e in entries(d,'board.card')])
    add('unknown-claims',lambda d:[e['response']['record'].update(claims=None) for e in entries(d,'board.card')])
    add('changed-dependency-head',lambda d:[e['response']['record']['dependencies'][0].update(head='7'*40) for e in entries(d,'board.card')])
    add('dependency-merged-outside-base',lambda d:record(d,'github.ancestry').update(ancestor=False))
    add('dependency-changed-at-fence',lambda d:record(d,'github.dependency',2).update(head='7'*40))
    add('unmerged-dependency',lambda d:record(d,'github.dependency').update(merged=False))
    add('wrong-merged-dependency-parent',lambda d:record(d,'github.dependency')['parents'].reverse())
    for field,value in [('repository','other/repo'),('repository_id',999),('app_id',999),('app','other-app'),
                        ('workflow','other.yml'),('workflow_id',999),('event','push'),('head','0'*40),
                        ('base','0'*40),('attempt',2),('jobs_complete',False),('required_binding_complete',False)]:
        add('ci-'+field,lambda d,f=field,v=value:rows(d,'github.ci')[0].update({f:v}))
    for field,value in [('name','other-gate'),('head','0'*40),('attempt',2),('run_id',999),
                        ('status','queued'),('conclusion','failure')]:
        add('job-'+field,lambda d,f=field,v=value:rows(d,'github.ci')[0]['jobs'][0].update({f:v}))
    add('wrong-tested-tree',lambda d:rows(d,'github.ci')[0]['tested_tree'].update(tree='0'*40))
    add('wrong-tested-tree-attempt',lambda d:rows(d,'github.ci')[0]['tested_tree'].update(attempt=2))
    add('wrong-tested-parent',lambda d:record(d,'github.commit')['parents'].reverse())
    add('draft',lambda d:[e['response']['record'].update(draft=True) for e in entries(d,'github.pull')])
    add('closed',lambda d:[e['response']['record'].update(open=False) for e in entries(d,'github.pull')])
    add('unknown-conflict',lambda d:[e['response']['record'].update(conflicted=None) for e in entries(d,'github.pull')])
    add('changed-pull-fence',lambda d:record(d,'github.pull',1).update(head='0'*40))
    add('changed-main-fence',lambda d:record(d,'github.main',1).update(sha='0'*40))
    add('changed-board-fence',lambda d:record(d,'board.card',1).update(revision=2))
    add('changed-owner-fence',lambda d:record(d,'owner.fence').update(sequence=2))
    add('foreign-response-repo',lambda d:d['replies'][0]['response'].update(repository='other/repo'))
    add('mixed-capture',lambda d:d['replies'][5]['response'].update(capture_id='other-frame'))
    add('stale-capture',lambda d:d['replies'][5]['response'].update(observed_at=169))
    add('future-capture',lambda d:d['replies'][5]['response'].update(observed_at=201))
    add('redirect',lambda d:d['replies'][0]['response'].update(status=302,host='elsewhere.example'))
    add('partial-graphql',lambda d:entries(d,'github.threads')[0]['response'].update(errors=['partial field']))
    add('truncated-read',lambda d:entries(d,'github.timeline')[0]['response'].update(truncated=True))
    add('unsupported-threads',lambda d:entries(d,'github.threads')[0]['response'].update(status=501))
    add('incomplete-pages',lambda d:entries(d,'github.timeline')[0]['response'].update(complete=False))
    add('wrong-page-cursor',lambda d:entries(d,'github.timeline')[0]['response'].update(complete=False,next_page=4))
    add('wrong-group-parents',lambda d:record(d,'github.queue')['parents'].reverse(),'queued_finality')
    add('wrong-queue-incarnation',lambda d:record(d,'github.queue').update(incarnation_complete=False),'queued_finality')
    add('wrong-queue-source-head',lambda d:record(d,'github.queue').update(source_head='0'*40),'queued_finality')
    add('missing-original-intent',lambda d:record(d,'owner.verified_receipts').update(original_intent=None),'queued_finality')
    add('wrong-original-intent-head',lambda d:record(d,'owner.verified_receipts')['original_intent']['snapshot']['identity'].update(head='0'*40),'queued_finality')
    add('expired-original-receipt',lambda d:record(d,'owner.verified_receipts')['original_intent'].update(expires_at=200),'queued_finality')
    add('missing-original-reference',lambda d:record(d,'owner.verified_receipts')['original_intent'].update(reference=''),'queued_finality')
    add('wrong-original-time',lambda d:record(d,'owner.verified_receipts')['original_intent'].update(decided_at=201),'queued_finality')
    add('wrong-original-key',lambda d:record(d,'owner.verified_receipts')['original_intent'].update(key='unbound'),'queued_finality')
    add('wrong-original-operation',lambda d:record(d,'owner.verified_receipts')['original_intent']['operation'].update(head='0'*40),'queued_finality')
    add('unapproved-newer-base',lambda d:record(d,'owner.verified_receipts')['base_advance'].update(approved=False),'queued_finality',True)
    add('expired-newer-base',lambda d:record(d,'owner.verified_receipts')['base_advance'].update(expires_at=200),'queued_finality',True)
    add('future-owner',lambda d:record(d,'owner.verified_receipts')['authorization'].update(issued_at=201))
    add('missing-owner-reference',lambda d:record(d,'owner.verified_receipts')['authorization'].update(reference=''))
    add('incomplete-owner-holds',lambda d:record(d,'owner.verified_receipts').update(holds_complete=False))
    add('incomplete-claims',lambda d:[e['response']['record'].update(claims_complete=False) for e in entries(d,'board.card')])
    add('incomplete-dependencies',lambda d:[e['response']['record'].update(dependencies_complete=False) for e in entries(d,'board.card')])
    add('wrong-board-declaration',lambda d:[e['response']['record'].update(declared_head='0'*40) for e in entries(d,'board.card')])
    add('wrong-base-advance-action',lambda d:record(d,'owner.verified_receipts')['base_advance'].update(action='deploy'),'queued_finality',True)
    for field,value in [('repository','other/repo'),('app_id',999),('workflow','other.yml'),
                        ('event','pull_request'),('head','0'*40),('base','0'*40),('attempt',2)]:
        add('merge-group-ci-'+field,lambda d,f=field,v=value:rows(d,'github.ci')[1].update({f:v}),'queued_finality',True)
    def codex(data: dict, field: str, value: object) -> None:
        rows(data,'github.reviews').clear()
        private=record(data,'owner.verified_receipts')
        private['review_receipt']=copy.deepcopy(private['authorization'])
        private['review_receipt'].update(issuer='reviewer',reference='synthetic-codex',action='review')
        private['review_receipt'][field]=value
    for field,value in [('issuer','builder'),('expires_at',200),('revoked',True),('action','enqueue'),('reference','')]:
        add('codex-'+field,lambda d,f=field,v=value:codex(d,f,v))
    # Old approvals/CI remain old even if read again with a fresh capture fence.
    def stale(data: dict, review: bool) -> None:
        retime(data,5000,'synthetic-stale')
        auth=record(data,'owner.verified_receipts')['authorization'];auth.update(issued_at=4900,expires_at=5100)
        rows(data,'github.reviews')[0]['submitted_at']=100 if review else 4900
        rows(data,'github.ci')[0]['jobs'][0]['completed_at']=4900 if review else 100
    add('stale-review-age',lambda d:stale(d,True),at=5000)
    add('stale-ci-age',lambda d:stale(d,False),at=5000)
    return cases


class ObserveTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp=tempfile.TemporaryDirectory();self.addCleanup(self.tmp.cleanup)
        self.path=Path(self.tmp.name);self.db=self.path/'shadow.db'

    def cli(self, data: dict, at: int = 200, crash: str | None = None, code: int = 0) -> dict:
        path=self.path/'transport.json';path.write_text(json.dumps(data))
        args=[sys.executable,str(CLI),'--once','--opt-in','--fake-transport',str(path),'--db',str(self.db),'--at',str(at)]
        if crash:args+=['--crash-at',crash]
        result=subprocess.run(args,text=True,capture_output=True)
        self.assertEqual(result.returncode,code,result.stderr)
        return json.loads(result.stdout) if code==0 else dict(stderr=result.stderr)

    def test_both_stages_and_authorized_newer_base(self) -> None:
        for name,stage,newer in [('pre','pre_enqueue',False),('group','queued_finality',False),('advance','queued_finality',True)]:
            self.db=self.path/(name+'.db')
            result=self.cli(fixtures.capture(stage,newer))
            self.assertEqual(result['gaps'],[])
            self.assertTrue(result['shadow']['current'][0]['would_admit'])
            self.assertEqual(result['shadow']['current'][0]['stage'],stage)
            self.assertEqual(result['activation'],'disabled')

    def test_all_enumerated_negatives_have_zero_false_admissions(self) -> None:
        for name,data,at in negatives():
            with self.subTest(name=name):
                self.db=self.path/(name+'.db')
                result=self.cli(data,at)
                self.assertEqual(len(result['shadow']['current']),1)
                self.assertFalse(result['shadow']['current'][0]['would_admit'],name)

    def test_verified_codex_receipt_can_replace_missing_formal_review(self) -> None:
        data=fixtures.capture();rows(data,'github.reviews').clear()
        private=record(data,'owner.verified_receipts')
        private['review_receipt']=copy.deepcopy(private['authorization'])
        private['review_receipt'].update(issuer='reviewer',reference='synthetic-codex-receipt',action='review')
        reseal(data)
        self.assertTrue(self.cli(data)['shadow']['current'][0]['would_admit'])

    def test_pre_enqueue_to_newer_base_finality_uses_original_committed_receipt(self) -> None:
        pre=fixtures.capture();record(pre,'owner.verified_receipts')['authorization']['expires_at']=300;reseal(pre)
        admitted=self.cli(pre)
        old=admitted['shadow']['current'][0]
        with sqlite3.connect(self.db) as db:
            original=json.loads(db.execute('SELECT body FROM snapshots WHERE hash=?',(old['snapshot_hash'],)).fetchone()[0])
        group=fixtures.capture('queued_finality',True);retime(group,201,'next-incarnation')
        private=record(group,'owner.verified_receipts');private['sequence']=2
        private['authorization']['expires_at']=300;private['base_advance']['expires_at']=300
        prior=private['original_intent']
        prior.update(snapshot=original,snapshot_hash=core.digest(original),key=core.snapshot(original).identity.key,
                     decided_at=old['evaluated_at'],attested_at=201,expires_at=300,reference='receipt:'+old['id'])
        reseal(group)
        finality=self.cli(group,201)
        self.assertEqual(finality['gaps'],[])
        self.assertTrue(finality['shadow']['current'][0]['would_finalize'])
        self.assertEqual(finality['shadow']['counts']['intents'],2)
        self.assertEqual(finality['checkpoint'],2)

    def test_bad_private_proof_or_incomplete_hold_coverage_cannot_authorize(self) -> None:
        for field in ['fixture_verified_hash','hold_coverage']:
            self.db=self.path/(field+'.db');data=fixtures.capture()
            private=record(data,'owner.verified_receipts')
            private[field]='invalid' if field=='fixture_verified_hash' else {}
            if field=='hold_coverage':fixtures.seal(private)
            self.assertFalse(self.cli(data)['shadow']['current'][0]['would_admit'])

    def test_duplicate_frame_and_expiry_without_new_reads(self) -> None:
        data=fixtures.capture();first=self.cli(data)
        repeated=self.cli(data)
        self.assertEqual(repeated['shadow'],first['shadow'])
        self.assertEqual(repeated['source_receipts'],[])
        self.assertEqual(repeated['delivery_mode'],'cached_capture')
        expired=self.cli(data,201)
        self.assertFalse(expired['shadow']['current'][0]['would_admit'])
        self.assertEqual(expired['shadow']['counts']['deliveries'],1)
        self.assertEqual(expired['shadow']['counts']['intents'],1)

    def test_crash_before_after_commit_and_lost_ack_replay(self) -> None:
        data=fixtures.capture()
        for point,code in [('before_commit',71),('after_commit',72)]:
            self.db=self.path/(point+'.db')
            self.cli(data,crash=point,code=code)
            state=json.loads(Path(str(self.db)+'.observer.json').read_text())
            self.assertEqual(state['revision'],0)
            self.assertIsNotNone(state['pending'])
            with sqlite3.connect(self.db) as db:
                self.assertEqual(db.execute('SELECT count(*) FROM deliveries').fetchone()[0],0 if code==71 else 1)
            recovered=self.cli(data)
            self.assertTrue(recovered['shadow']['current'][0]['would_admit'])
            self.assertTrue(recovered['recovered_pending'])
            self.assertEqual(recovered['delivery_mode'],'journal_recovery')
            self.assertEqual(recovered['new_reads'],0)
            self.assertEqual(recovered['shadow']['counts']['deliveries'],1)
            self.assertEqual(recovered['shadow']['counts']['intents'],1)
            state=json.loads(Path(str(self.db)+'.observer.json').read_text())
            self.assertEqual(state['revision'],1);self.assertIsNone(state['pending'])

    def test_overlapping_pages_duplicate_and_out_of_order_dismissal(self) -> None:
        data=fixtures.capture()
        index=next(i for i,e in enumerate(data['replies']) if e['request']['operation']=='github.timeline')
        first=data['replies'][index]
        first['response'].update(complete=False,next_page=2)
        second=copy.deepcopy(first);second['request']['page']=2
        second['response'].update(complete=True,next_page=None)
        data['replies'].insert(index+1,second);reseal(data)
        self.assertTrue(self.cli(data)['shadow']['current'][0]['would_admit'])
        self.db=self.path/'dismissed.db'
        second['response']['items'].append(dict(id=1,event='review_dismissed',at=120,review_id=20));reseal(data)
        self.assertFalse(self.cli(data)['shadow']['current'][0]['would_admit'])
        self.db=self.path/'conflict.db'
        second['response']['items'][0]['at']=151
        self.assertIn('conflicting_overlap',self.cli(data)['gaps'][0])

    def test_named_reads_no_writes_live_transport_or_foreign_subject(self) -> None:
        data=fixtures.capture();config=core.record(adapter.Config,data['config'])
        transport=adapter.FakeTransport([]);reader=adapter.Reads(transport,config,200)
        for operation,subject in [('github.enqueue','1'),('board.card_move','1'),('github.commit','../../other'),('github.pull','2')]:
            with self.assertRaises(adapter.Gap):reader.page(operation,subject)
        self.assertEqual(transport.calls,[])
        transport.fixture_only=False
        with self.assertRaisesRegex(adapter.Gap,'unconfigured_production_transport'):adapter.Reads(transport,config,200)
        data['config']['repository']='other/repo'
        self.assertIn('unsupported_scope',self.cli(data,code=2)['stderr'])

    def test_one_writer_and_explicit_opt_in(self) -> None:
        with adapter.writer_lock(self.db):
            self.assertIn('observer_writer_busy',self.cli(fixtures.capture(),code=2)['stderr'])
        result=subprocess.run([sys.executable,str(CLI),'--db',str(self.db),'--at','200'],capture_output=True,text=True)
        self.assertEqual(result.returncode,2)
        self.assertFalse(self.db.exists())

    def test_rate_backoff_is_bounded_and_never_sleeps_or_retries(self) -> None:
        data=fixtures.capture();data['replies'][0]['response'].update(status=429,retry_after=5)
        result=self.cli(data)
        self.assertFalse(result['shadow']['current'][0]['would_admit'])
        self.assertEqual(len(result['source_receipts']),1)
        self.assertIn('backoff_active',self.cli(data,201,code=2)['stderr'])
        next_data=fixtures.capture();retime(next_data,205,'fresh-after-backoff')
        record(next_data,'owner.verified_receipts')['authorization']['expires_at']=300;reseal(next_data)
        self.assertTrue(self.cli(next_data,205)['shadow']['current'][0]['would_admit'])
        self.db=self.path/'unbounded.db';data['replies'][0]['response']['retry_after']=100000
        self.assertIn('unbounded_retry_after',self.cli(data)['gaps'])

    def test_late_frames_cannot_undo_known_board_hold_or_revocation(self) -> None:
        for held in [True,False]:
            self.db=self.path/(str(held)+'.db')
            first=fixtures.capture();record(first,'owner.verified_receipts')['authorization']['expires_at']=300;reseal(first)
            self.assertTrue(self.cli(first)['shadow']['current'][0]['would_admit'])
            newer=copy.deepcopy(first);retime(newer,201,'held-or-revoked')
            record(newer,'owner.verified_receipts')['sequence']=2
            if held:
                for entry in entries(newer,'board.card'):entry['response']['record'].update(revision=2,holds=['owner-hold'])
            else:record(newer,'owner.verified_receipts')['authorization']['revoked']=True
            reseal(newer)
            self.assertFalse(self.cli(newer,201)['shadow']['current'][0]['would_admit'])
            self.assertFalse(self.cli(first,202)['shadow']['current'][0]['would_admit'])
            late=copy.deepcopy(first);retime(late,203,'late-backfill')
            self.assertFalse(self.cli(late,203)['shadow']['current'][0]['would_admit'])

    def test_immutable_capture_conflict_uses_existing_shadow_quarantine(self) -> None:
        data=fixtures.capture();self.cli(data)
        changed=copy.deepcopy(data)
        for e in entries(changed,'github.pull'):e['response']['record']['draft']=True
        result=self.cli(changed)
        self.assertFalse(result['shadow']['current'][0]['would_admit'])
        self.assertTrue(result['shadow']['quarantined_prs'])

    def test_authority_revision_conflict_requires_new_authoritative_version(self) -> None:
        first=fixtures.capture();record(first,'owner.verified_receipts')['authorization']['expires_at']=300;reseal(first)
        self.cli(first)
        conflict=copy.deepcopy(first);retime(conflict,201,'conflicting-card')
        for e in entries(conflict,'board.card'):e['response']['record']['holds']=['new-hold-without-revision']
        reseal(conflict)
        self.assertIn('conflicting_authority_revision:card',self.cli(conflict,201)['gaps'])
        backfill=copy.deepcopy(first);retime(backfill,202,'backfill-after-conflict')
        self.assertFalse(self.cli(backfill,202)['shadow']['current'][0]['would_admit'])

    def test_collection_fences_catch_review_and_ci_changes(self) -> None:
        for operation in ['github.reviews','github.ci']:
            self.db=self.path/(operation+'.db');data=fixtures.capture()
            fenced=entries(data,operation)[1]['response']['items']
            if operation=='github.reviews':fenced[0]['state']='DISMISSED'
            else:fenced[0]['attempt']=2
            # Retain the first-read hold coverage; later changing facts must stop capture.
            result=self.cli(data)
            self.assertFalse(result['shadow']['current'][0]['would_admit'])
            self.assertIn('collection_fence_changed',result['gaps'][0])

    def test_page_read_and_body_budgets(self) -> None:
        data=fixtures.capture()
        index=next(i for i,e in enumerate(data['replies']) if e['request']['operation']=='github.timeline')
        template=data['replies'][index]
        pages=[]
        for number in range(1,adapter.MAX_PAGES+1):
            page=copy.deepcopy(template);page['request']['page']=number
            page['response'].update(complete=False,next_page=number+1);pages.append(page)
        data['replies'][index:index+1]=pages
        result=self.cli(data)
        self.assertIn('page_budget:github.timeline',result['gaps'])
        self.assertFalse(result['shadow']['current'][0]['would_admit'])
        request=fixtures.capture()['replies'][0]
        config=core.record(adapter.Config,fixtures.capture()['config'])
        transport=adapter.FakeTransport([copy.deepcopy(request) for _ in range(adapter.MAX_READS)])
        reader=adapter.Reads(transport,config,200)
        for _ in range(adapter.MAX_READS):reader.page('github.repository',adapter.shadow.REPO)
        with self.assertRaisesRegex(adapter.Gap,'read_budget'):reader.page('github.repository',adapter.shadow.REPO)
        self.assertEqual(len(transport.calls),adapter.MAX_READS)
        self.db=self.path/'body.db';data=fixtures.capture()
        data['replies'][0]['response']['record']['padding']='x'*adapter.MAX_BYTES
        self.assertIn('response_size',self.cli(data)['gaps'])

    def test_refuses_unowned_or_missing_ledger_instead_of_reusing_old_admission(self) -> None:
        data=fixtures.capture();config=core.record(adapter.Config,data['config'])
        ledger=adapter.shadow.ShadowLedger(self.db,config.policy);ledger.db.close()
        self.assertIn('requires_its_checkpoint',self.cli(data,code=2)['stderr'])
        self.assertFalse(Path(str(self.db)+'.observer.json').exists())
        self.db=self.path/'owned.db';self.cli(data)
        self.assertEqual(self.db.stat().st_mode & 0o777,0o600)
        self.db.unlink()
        self.assertIn('committed_shadow_ledger_missing',self.cli(data,code=2)['stderr'])
        self.assertFalse(self.db.exists())

    def test_fixtures_and_immutable_phase_manifests(self) -> None:
        before=[(FIXTURES/(name+'.json')).read_bytes() for name in ['pre_enqueue','finality','newer_base']]
        fixtures.build()
        self.assertEqual(before,[(FIXTURES/(name+'.json')).read_bytes() for name in ['pre_enqueue','finality','newer_base']])
        for path in ['docs/integration-replay/SHA256SUMS','docs/integration-shadow/SHA256SUMS']:
            result=subprocess.run(['sha256sum','-c',path],cwd=ROOT,capture_output=True,text=True)
            self.assertEqual(result.returncode,0,result.stdout+result.stderr)


if __name__=='__main__':unittest.main()
