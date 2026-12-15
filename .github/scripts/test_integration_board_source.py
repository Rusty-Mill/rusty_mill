"""P1A source projection through the existing raw fixture CLI; no live clients."""
import copy
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import uuid

import integration_readers as readers
from test_integration_services import raw_fixture, body, ROOT, BASE, HEAD

FIXTURE=json.loads((ROOT/'docs/integration-observe/p1a/source.json').read_text())


def fixture():
    data=raw_fixture()
    data['board']=[dict(card=copy.deepcopy(FIXTURE['card']))]
    data['board_projections']=[copy.deepcopy(FIXTURE['projection'])]
    body(data,'/pulls/1')['id']=101
    body(data,'/pulls/901')['id']=1901
    return data


class BoardSourceTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.addCleanup(self.tmp.cleanup)
        self.root=Path(self.tmp.name);self.db=self.root/'shadow.db'

    def cli(self,data,at=200):
        path=self.root/'raw.json';path.write_text(json.dumps(data))
        result=subprocess.run([sys.executable,str(ROOT/'.github/scripts/integration_service_fixture.py'),
            '--once','--opt-in','--raw-fixture',str(path),'--db',str(self.db),'--at',str(at)],capture_output=True,text=True)
        self.assertEqual(result.returncode,0,result.stderr)
        return json.loads(result.stdout)

    def context(self):return dict(repository=readers.REPO,repository_id=1000,pr=1,pr_id=101,head=HEAD,base=BASE)
    def facts(self,p=None,card=None,context=None):return readers.board_projection(p or FIXTURE['projection'],card or FIXTURE['card'],context or self.context())

    def test_cross_language_projection_exact_empty_and_dependency_facts(self):
        self.assertEqual(self.facts()['dependencies'],[dict(pr=901,pr_id=1901,head='f'*40)])
        p=copy.deepcopy(FIXTURE['projection']);card=copy.deepcopy(FIXTURE['card'])
        p['dependencies']=[];p['history'][0]['update']['change']['dependencies']=[]
        card['deps']=[];card['pr_source']['history']=copy.deepcopy(p['history'])
        facts=self.facts(p,card);self.assertEqual(facts['holds'],[]);self.assertEqual(facts['dependencies'],[])
        self.assertTrue(facts['holds_complete']);self.assertTrue(facts['dependencies_complete'])

    def test_saturated_valid_history_cannot_certify_cli_clearance(self):
        # Auto-discovered by ci.yml plan-tests on Ubuntu. The Rust regression
        # separately proves the refused hold leaves real Board state unchanged
        # on both Windows and Unix; its actual Board-to-CLI bridge runs on Unix.
        for complete in [False,True]:
            with self.subTest(complete=complete):
                data=fixture();p=data['board_projections'][0];card=data['board'][0]['card']
                declaration=copy.deepcopy(p['history'][0]['update']['change'])
                history=[dict(update=dict(id=str(uuid.uuid4()),if_rev=revision-1,
                             change=copy.deepcopy(declaration)),actor='fixture-owner',at_ms=100,revision=revision)
                         for revision in range(1,129)]
                p.update(revision=128,complete=complete,history=history,holds=[])
                card.update(rev=128);card['pr_source']['history']=copy.deepcopy(history)
                self.db=self.root/('saturated-'+str(complete)+'.db')
                result=self.cli(data)
                self.assertFalse(result['shadow']['current'][0]['would_admit'])
                self.assertTrue(any('board_projection_invalid_or_incomplete' in g for g in result['gaps']),result['gaps'])

    def test_wrong_identity_head_base_unknown_source_partial_truncated_revision(self):
        mutations=[lambda p:p.update(source='unknown'),lambda p:p.update(complete=False),
            lambda p:p.update(revision=0),lambda p:p.update(coverage=[]),lambda p:p.update(history=[]),
            lambda p:p['candidate'].update(head='b'*40),lambda p:p['candidate'].update(base='c'*40),
            lambda p:p['candidate']['pull'].update(pr=2),lambda p:p['candidate']['pull'].update(pr_id=102),
            lambda p:p['candidate']['pull'].update(repository_id=999),lambda p:p.update(dependencies=[]),
            lambda p:p.update(holds=['omitted-history']),lambda p:p.update(extra='unknown')]
        for mutate in mutations:
            with self.subTest(mutate=mutate):
                p=copy.deepcopy(FIXTURE['projection']);mutate(p)
                with self.assertRaises(readers.Unavailable):self.facts(p)

    def test_actual_service_entry_reaches_existing_verifier_but_private_authority_remains_unavailable(self):
        result=self.cli(fixture())
        self.assertFalse(result['shadow']['current'][0]['would_admit'])
        self.assertNotIn('board_declaration_scope_or_claims',result['gaps'])
        self.assertFalse(any('board_projection_invalid' in g for g in result['gaps']))
        self.assertTrue(any('private_authenticated' in g for g in result['gaps']))
        # Same delivery uses the existing ledger, not a P1A reporting path.
        again=self.cli(fixture(),201);self.assertFalse(again['shadow']['current'][0]['would_admit'])

    def test_dependency_head_identity_ancestry_and_done_without_merge(self):
        cases=[('head',lambda d:body(d,'/pulls/901')['head'].update(sha='e'*40)),
               ('identity',lambda d:body(d,'/pulls/901').update(id=1902)),
               ('unmerged',lambda d:body(d,'/pulls/901').update(merged=False,merged_at=None)),
               ('ancestry',lambda d:body(d,'/compare/').update(status='diverged'))]
        for name,mutate in cases:
            with self.subTest(name=name):
                self.db=self.root/(name+'.db');data=fixture();mutate(data)
                data['board'][0]['card'].update(column='Done',done_ms=100)
                result=self.cli(data);self.assertFalse(result['shadow']['current'][0]['would_admit'])
                self.assertTrue(any('dependency_' in g for g in result['gaps']),result['gaps'])

    def test_projection_changes_and_backward_revision_are_fenced(self):
        data=fixture();p=copy.deepcopy(data['board_projections'][0]);p['holds']=['missing-placement']
        data['board_projections'].append(p)
        result=self.cli(data);self.assertFalse(result['shadow']['current'][0]['would_admit'])
        self.assertTrue(any('board_final_revision_unavailable' in g for g in result['gaps']))
        # Existing adapter ledger revision floors also reject a restored card.
        self.db=self.root/'restore.db';newer=fixture()
        newer['board'][0]['card']['rev']=2;newer['board_projections'][0]['revision']=2
        self.cli(newer)
        older=fixture();older['config']['capture_id']='older-restored-board'
        result=self.cli(older,201);self.assertFalse(result['shadow']['current'][0]['would_admit'])
        self.assertTrue(any('late_authority_revision:card' in g for g in result['gaps']),result['gaps'])

    def test_pr_wide_and_head_scoped_holds_and_release_aba(self):
        p=copy.deepcopy(FIXTURE['projection']);card=copy.deepcopy(FIXTURE['card'])
        def append(change):
            rev=p['revision']+1;uid=str(uuid.uuid4())
            p['history'].append(dict(update=dict(id=uid,if_rev=rev-1,change=change),actor='fixture-owner',at_ms=100,revision=rev))
            p['revision']=rev;card['rev']=rev;card['pr_source']['history']=copy.deepcopy(p['history']);return uid
        h=append(dict(kind='place',head=None,reason='PR hold'));p['holds']=[h];self.assertEqual(len(self.facts(p,card)['holds']),1)
        append(dict(kind='release',placement=h));p['holds']=[];self.assertEqual(self.facts(p,card)['holds'],[])
        h2=append(dict(kind='place',head=None,reason='new incarnation'));p['holds']=[h2]
        append(dict(kind='release',placement=h))
        with self.assertRaises(readers.Unavailable):self.facts(p,card)
