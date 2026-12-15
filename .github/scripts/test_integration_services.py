"""Raw provider-shaped fake reads; never instantiate a network exchange."""
import base64
import copy
from dataclasses import asdict
import io
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import zipfile

import integration_checkout as checkout
from ci_plan import required_job_keys
import integration_observe as adapter
import integration_readers as readers
import integration_replay as core
import integration_service_fixture as fixture
import integration_services as services

ROOT=Path(__file__).resolve().parents[2]
REPO=readers.REPO
HEAD='a'*40;BASE='b'*40;MERGE='c'*40;TREE='d'*40;DEP='e'*40;DH='f'*40
STAMP='1970-01-01T00:03:10Z'


def raw_fixture(stage='pre_enqueue'):
    config=dict(repository=REPO,repository_id=1000,base_ref='main',pr=1,stage=stage,card_id='1787',
                app_id=1001,workflow_id=42,capture_id='raw-synthetic-'+stage,reviewers=['reviewer'],authorizers=['owner'])
    profile=dict(id=1000,full_name=REPO)
    pull=dict(number=1,base=dict(ref='main',sha=BASE,repo=profile),head=dict(sha=HEAD,repo=profile),
              state='open',draft=False,mergeable=True,user=dict(login='builder'),updated_at=STAMP,
              merge_commit_sha=MERGE,merged=False,merged_at=None)
    http={};archives={}
    def add(path, data, method='GET', query=None, **extra):
        key=method+' '+path+(' '+query if query else '')
        http[key]=[dict(json=data,**extra)]
    def page(path,data):
        if isinstance(data,dict):data['total_count']=len(next(iter(data.values())))
        add(path+('&' if '?' in path else '?')+'per_page=100&page=1',data)
    prefix='/repos/'+REPO
    add(prefix,dict(**profile,default_branch='main'))
    add(prefix+'/pulls/1',pull)
    add(prefix+'/git/ref/heads/main',dict(ref='refs/heads/main',object=dict(type='commit',sha=BASE)))
    page(prefix+'/issues/1/timeline',[dict(id=10,event='commented',created_at=STAMP)])
    page(prefix+'/pulls/1/reviews',[dict(id=20,pull_request_url='https://api.github.com'+prefix+'/pulls/1',
         user=dict(login='reviewer'),commit_id=HEAD,state='APPROVED',submitted_at=STAMP)])
    add('/graphql',dict(data=dict(repository=dict(id='R_SYNTHETIC',databaseId=1000,
        pullRequest=dict(reviewThreads=dict(nodes=[],pageInfo=dict(hasNextPage=False,endCursor=None)))))),
        method='POST',query=readers.THREAD_QUERY)
    group='1'*40
    add('/graphql',dict(data=dict(repository=dict(id='R_SYNTHETIC',databaseId=1000,mergeQueue=dict(entries=dict(
        nodes=[dict(id='QUEUE_SYNTHETIC',pullRequest=dict(number=1,headRefOid=HEAD),baseCommit=dict(oid=BASE),
                    headCommit=dict(oid=group,parents=dict(nodes=[dict(oid=BASE),dict(oid=HEAD)],pageInfo=dict(hasNextPage=False))))],
        pageInfo=dict(hasNextPage=False,endCursor=None)))))),method='POST',query=readers.QUEUE_QUERY)
    for i,(event,head,commit) in enumerate([('pull_request',HEAD,MERGE)]+([('merge_group',group,group)] if stage=='queued_finality' else [])):
        run_id=10001+i;check_id=20001+i;suite=30001+i;artifact=40001+i
        check=dict(id=check_id,name='required-gate',app=dict(id=1001,slug='github-actions'),head_sha=head,
                   check_suite=dict(id=suite),status='completed',conclusion='success')
        page(prefix+f'/commits/{head}/check-runs?check_name=required-gate&filter=latest',dict(check_runs=[check]))
        run=dict(id=run_id,run_number=10+i,run_attempt=1,head_sha=head,event=event,workflow_id=42,
                 check_suite_id=suite,repository=profile,path='.github/workflows/ci.yml',status='completed',conclusion='success')
        page(prefix+f'/actions/workflows/42/runs?head_sha={head}&event={event}',dict(workflow_runs=[run]))
        add(prefix+f'/actions/runs/{run_id}',run)
        page(prefix+f'/actions/runs/{run_id}/attempts/1/jobs',dict(jobs=[dict(id=50001+i,name='required-gate',
             check_run_url=f'https://api.github.com{prefix}/check-runs/{check_id}',run_id=run_id,run_attempt=1,
             head_sha=head,status='completed',conclusion='success',completed_at=STAMP)]))
        page(prefix+f'/actions/runs/{run_id}/artifacts?name=tested-tree',dict(artifacts=[dict(id=artifact,
             name='tested-tree',expired=False,workflow_run=dict(id=run_id,repository_id=1000,head_sha=head))]))
        keys=required_job_keys((ROOT/'.github/workflows/ci.yml').read_text())
        receipts=[]
        jobs=http['GET '+prefix+f'/actions/runs/{run_id}/attempts/1/jobs?per_page=100&page=1'][0]['json']
        for index,job_key in enumerate(keys):
            job_id=60001+i*100+index
            jobs['jobs'].append(dict(id=job_id,name=job_key,run_id=run_id,run_attempt=1,head_sha=head,
                                     status='completed',conclusion='success',completed_at=STAMP))
            receipts.append(dict(id=job_id,key=job_key,name=job_key,mode='executed',
                                 checkout=dict(commit=commit,tree=TREE,parents=[BASE,HEAD])))
        jobs['total_count']=len(jobs['jobs'])
        record=dict(schema=checkout.SCHEMA,repository=REPO,repository_id=1000,workflow_id=42,
                    workflow='.github/workflows/ci.yml',event=event,provider_head=head,run_id=run_id,attempt=1,
                    producer_job_id=50001+i,required_keys=keys,jobs=receipts)
        blob=io.BytesIO()
        with zipfile.ZipFile(blob,'w') as z:
            z.writestr(zipfile.ZipInfo(adapter.TESTED_RECORD_FILE,(1980,1,1,0,0,0)),TREE+' '+BASE+'\n')
            z.writestr(zipfile.ZipInfo(checkout.CHECKOUT_FILE,(1980,1,1,0,0,0)),checkout.canonical(record))
        archives[str(artifact)]=base64.b64encode(blob.getvalue()).decode()
        body_digest='sha256:'+hashlib.sha256(blob.getvalue()).hexdigest()
        artifact_key='GET '+prefix+f'/actions/runs/{run_id}/artifacts?name=tested-tree&per_page=100&page=1'
        http[artifact_key][0]['json']['artifacts'][0].update(digest=body_digest,size_in_bytes=len(blob.getvalue()))
        http['GET '+prefix+f'/actions/artifacts/{artifact}/zip']=[dict(json={},status=302,
            headers={'location':'https://synthetic-download.invalid/archive?synthetic=discarded'})]
        add(prefix+'/git/commits/'+commit,dict(sha=commit,tree=dict(sha=TREE),parents=[dict(sha=BASE),dict(sha=HEAD)]))
    dep=copy.deepcopy(pull);dep.update(number=901,merged=True,merged_at=STAMP,merge_commit_sha=DEP)
    dep['head']['sha']=DH
    add(prefix+'/pulls/901',dep)
    add(prefix+'/git/commits/'+DEP,dict(sha=DEP,tree=dict(sha=TREE),parents=[dict(sha=BASE),dict(sha=DH)]))
    add(prefix+'/compare/'+DEP+'...'+BASE,dict(status='ahead',base_commit=dict(sha=DEP),merge_base_commit=dict(sha=DEP)))
    board=dict(card=dict(id='synthetic-card-id',number=1787,rev=1,project='rusty_mill',claim=None,
                        comments=[],deps=[],scope='Synthetic human text, not an authority schema.'))
    return dict(fixture_only=True,config=config,http=http,board=[board],archives=archives)


def key(data,contains):
    return next(k for k in data['http'] if contains in k)


def body(data,contains):
    return data['http'][key(data,contains)][0]['json']


SyntheticProducerVerifier=fixture.RawProducerVerifier

class ServiceTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.addCleanup(self.tmp.cleanup)
        self.path=Path(self.tmp.name);self.db=self.path/'shadow.db'

    def github(self,data):
        exchange=fixture.RawExchange(data['http'])
        return readers.GitHubReads(exchange,readers.InjectedAuth('synthetic-no-credential'),1000,1001,42,archives=fixture.archives(data,exchange),producer=checkout.ProducerBoundary(SyntheticProducerVerifier(data))),exchange

    def cli(self,data,at=200,crash=None,code=0):
        path=self.path/'raw.json';path.write_text(json.dumps(data))
        args=[sys.executable,str(ROOT/'.github/scripts/integration_service_fixture.py'),'--once','--opt-in',
              '--raw-fixture',str(path),'--db',str(self.db),'--at',str(at)]
        if crash:args+=['--crash-at',crash]
        proc=subprocess.run(args,capture_output=True,text=True)
        self.assertEqual(proc.returncode,code,proc.stderr)
        return json.loads(proc.stdout) if code==0 else proc

    def test_raw_service_entry_both_stages_block_unsupported_authority_not_all_clear(self):
        for stage in ['pre_enqueue','queued_finality']:
            self.db=self.path/(stage+'.db');result=self.cli(raw_fixture(stage))
            self.assertFalse(result['shadow']['current'][0]['would_admit'])
            self.assertIn('board_declaration_scope_or_claims',result['gaps'])
            self.assertIn('private_authenticated_revision_fence_unavailable',result['gaps'])
            self.assertGreater(result['http_reads'],10);self.assertEqual(result['board_reads'],2)

    def test_raw_ci_joins_latest_run_gate_attempt_artifact_and_commit(self):
        for stage in ['pre_enqueue','queued_finality']:
            gh,_=self.github(raw_fixture(stage));gh.pull(1)
            group=gh.queue(1) if stage=='queued_finality' else None
            rows=gh.required_ci(1,stage,group)
            self.assertEqual([r['event'] for r in rows],['pull_request']+(['merge_group'] if group else []))
            self.assertTrue(all(r['base']==BASE and r['tested_tree']['tree']==TREE for r in rows))

    def test_old_green_check_cannot_hide_newer_authorized_run(self):
        data=raw_fixture();runs=body(data,'/workflows/42/runs')['workflow_runs']
        newer=copy.deepcopy(runs[0]);newer.update(id=10002,run_number=11,check_suite_id=999)
        runs.append(newer);body(data,'/workflows/42/runs')['total_count']=2;gh,_=self.github(data);gh.pull(1)
        with self.assertRaisesRegex(readers.Unavailable,'old_gate_newer'):gh.required_ci(1,'pre_enqueue',None)

    def test_attempt_and_artifact_provenance_negatives(self):
        mutations=[('run-attempt',lambda d:d['http'][key(d,'/actions/runs/10001')][0].update(json={**body(d,'/actions/runs/10001'),'run_attempt':2})),
                   ('job-attempt',lambda d:body(d,'/attempts/1/jobs')['jobs'][0].update(run_attempt=2)),
                   ('job-check',lambda d:body(d,'/attempts/1/jobs')['jobs'][0].update(check_run_url='https://api.github.com/foreign')),
                   ('artifact-head',lambda d:body(d,'/artifacts?')['artifacts'][0]['workflow_run'].update(head_sha=DH)),
                   ('commit-parent',lambda d:body(d,'/git/commits/'+MERGE)['parents'].reverse()),
                   ('wrong-app',lambda d:body(d,'/check-runs?')['check_runs'][0]['app'].update(id=999)),
                   ('wrong-workflow',lambda d:body(d,'/actions/runs/10001').update(path='other.yml'))]
        # List and detail are independently delivered provider reads.
        for name,mutate in mutations:
            with self.subTest(name=name):
                data=raw_fixture();mutate(data);gh,_=self.github(data);gh.pull(1)
                with self.assertRaises((readers.Unavailable,KeyError)):gh.required_ci(1,'pre_enqueue',None)

    def test_rerun_artifact_not_attributed_by_time(self):
        data=raw_fixture()
        # Advance both independently read run responses and the exact attempt jobs.
        for contains in ['/workflows/42/runs','/actions/runs/10001']:
            raw=body(data,contains);run=raw['workflow_runs'][0] if 'workflow_runs' in raw else raw
            run['run_attempt']=2
        jobs=data['http'].pop(key(data,'/attempts/1/jobs'))
        for job in jobs[0]['json']['jobs']:job['run_attempt']=2
        data['http']['GET /repos/'+REPO+'/actions/runs/10001/attempts/2/jobs?per_page=100&page=1']=jobs
        gh,_=self.github(data);gh.pull(1)
        with self.assertRaisesRegex(readers.Unavailable,'checkout_context_binding'):gh.required_ci(1,'pre_enqueue',None)

    def test_dependency_must_be_ancestor_of_applicable_base(self):
        data=raw_fixture();gh,_=self.github(data)
        self.assertEqual(gh.dependency(901)['head'],DH)
        self.assertTrue(gh.ancestry(DEP,BASE)['ancestor'])
        body(data,'/compare/')['status']='diverged';gh,_=self.github(data)
        self.assertFalse(gh.ancestry(DEP,BASE)['ancestor'])
        data['http'][key(data,'/pulls/901')].append(dict(json={**body(data,'/pulls/901'),'updated_at':'1970-01-01T00:03:11Z'}))
        gh,_=self.github(data)
        self.assertNotEqual(gh.dependency(901),gh.dependency(901))

    def test_board_aba_revision_fenced_even_when_fields_return_same(self):
        data=raw_fixture();later=copy.deepcopy(data['board'][0]);later['card']['rev']=3;data['board'].append(later)
        result=self.cli(data)
        self.assertIn('board_revision_or_content_changed_during_capture',result['gaps'])
        self.assertFalse(result['shadow']['current'][0]['would_admit'])
        late=raw_fixture();late['config']['capture_id']='late-board-revision'
        result=self.cli(late,201)
        self.assertTrue(any('late_authority_revision:card' in gap for gap in result['gaps']))
        self.assertFalse(result['shadow']['current'][0]['would_admit'])

    def test_authority_unavailable_and_assertions_cannot_verify(self):
        request=readers.AuthorityRequest(REPO,1,'pre_enqueue',dict(head=HEAD),200,{})
        with self.assertRaisesRegex(readers.Unavailable,'interface_unavailable'):readers.AuthorityBoundary().snapshot(request)
        class Assertion:
            issuer_id='owner'
            def verify(self,envelope,request,issue):return envelope
        raw=dict(verified=True,issuer='owner',fixture_verified_hash='a'*64)
        with self.assertRaisesRegex(readers.Unavailable,'unverified_private'):
            readers.AuthorityBoundary(lambda r:raw,Assertion()).snapshot(request)
        class SelfHash:
            issuer_id='owner'
            def verify(self,envelope,request,issue):return issue(envelope)
        raw=dict(authorization=dict(issuer='owner',operation=request.operation),fixture_verified_hash='a'*64)
        with self.assertRaisesRegex(readers.Unavailable,'fixture_proof'):
            readers.AuthorityBoundary(lambda r:raw,SelfHash()).snapshot(request)

    def test_owner_aba_version_fence_uses_authenticated_verifier(self):
        data=raw_fixture();config=core.record(adapter.Config,data['config']);gh,_=self.github(data)
        sequence=iter([1,3])
        class AuthenticatedVerifier:
            issuer_id='owner'
            def verify(self,envelope,request,issue):
                # Privileged DI simulates an already authenticated verifier;
                # no input file can select or construct this implementation.
                return issue(dict(authorization=dict(issuer='owner',operation=request.operation),
                                  sequence=envelope,revocations_complete=True,holds=[]))
        boundary=readers.AuthorityBoundary(lambda r:next(sequence),AuthenticatedVerifier())
        transport=services.ServiceTransport(config,gh,readers.MillBoardReads(fixture.RawBoard(data['board'])),boundary,lambda:200)
        source=services.ServiceObservationSource(config,transport,200,1,{})
        _,observations=source.read()
        self.assertIn('owner_revision_or_content_changed_during_capture',source.gaps)
        self.assertFalse(core.evaluate(observations[0].snapshot,source.policy,200).eligible)

    def test_pagination_overlap_foreign_link_partial_and_bounded_backoff(self):
        data=raw_fixture();k=key(data,'/reviews?');r=copy.deepcopy(data['http'][k][0])
        data['http'][k][0]['headers']={'link':'<https://api.github.com/repos/'+REPO+'/pulls/1/reviews?per_page=100&page=2>; rel="next"'}
        data['http'][k.rsplit('page=1',1)[0]+'page=2']=[r]
        gh,_=self.github(data);self.assertEqual(len(gh.reviews(1)),1)
        data['http'][k][0]['headers']['link']='<https://evil.example/x>; rel="next"'
        gh,_=self.github(data)
        with self.assertRaisesRegex(readers.Unavailable,'foreign_or'):gh.reviews(1)
        for status in [429,503]:
            data=raw_fixture();data['http'][key(data,'/pulls/1')][0].update(status=status,headers={'retry-after':'5'})
            self.db=self.path/(str(status)+'.db');result=self.cli(data)
            self.assertIn('service_read_backoff',result['gaps'])
            self.assertIn('read_backoff_active',self.cli(data,201,code=2).stderr)
        data=raw_fixture();body(data,'POST /graphql')['errors']=[dict(message='partial')]
        gh,_=self.github(data)
        with self.assertRaisesRegex(readers.Unavailable,'partial_errors'):gh.threads(1)

    def test_redirect_and_writes_refused_without_exchange(self):
        gh,exchange=self.github(raw_fixture())
        with self.assertRaises(readers.Unavailable):gh._request('/graphql',query='mutation {enqueue}')
        with self.assertRaises(readers.Unavailable):gh._request('/repos/other/repo')
        self.assertEqual(exchange.calls,[])
        client=readers.HTTPSExchange()
        for req in [readers.Request('DELETE','api.github.com','/repos/'+REPO,{}),
                    readers.Request('GET','foreign.example','/',{}),
                    readers.Request('POST','api.github.com','/graphql',{},b'{"query":"mutation {enqueue}"}')]:
            with self.assertRaises(readers.Unavailable):client(req)
        with self.assertRaisesRegex(readers.Unavailable,'variable_scope'):
            client(readers.Request('POST','api.github.com','/graphql',{},json.dumps(dict(query=readers.THREAD_QUERY,
                variables=dict(owner='foreign',name='repository',number=1,cursor=None))).encode()))
        data=raw_fixture();data['http'][key(data,'/actions/artifacts/')][0].update(status=302,headers={'location':'https://foreign.example'})
        gh,_=self.github(data);gh.pull(1)
        with self.assertRaisesRegex(readers.Unavailable,'redirect_refused'):
            gh._request('/repos/'+REPO+'/actions/artifacts/40001/zip')

    def test_raw_identity_completeness_and_deadline_fail_closed(self):
        data=raw_fixture();body(data,'GET /repos/'+REPO)['id']=999
        result=self.cli(data)
        self.assertIn('unsupported_service_read:repository_identity',result['gaps'])
        self.assertFalse(result['shadow']['current'][0]['would_admit'])
        data=raw_fixture();body(data,'/check-runs?')['total_count']=2
        gh,_=self.github(data);gh.pull(1)
        with self.assertRaisesRegex(readers.Unavailable,'collection_incomplete'):gh.required_ci(1,'pre_enqueue',None)
        gh,exchange=self.github(raw_fixture());gh.clock=lambda:231;gh.deadline=230
        with self.assertRaisesRegex(readers.Unavailable,'capture_deadline'):gh.repository()
        self.assertEqual(exchange.calls,[])
        gh,_=self.github(raw_fixture())
        with self.assertRaisesRegex(readers.Unavailable,'repository_scope'):gh.get('/actions/runs/1/cancel')

    def test_exact_artifact_handoff_302_default_unavailable_and_no_url_retention(self):
        data=raw_fixture();gh,exchange=self.github(data);gh.pull(1)
        requests=[];original=gh.archives
        def capture(request):requests.append(request);return original(request)
        gh.archives=capture
        gh.required_ci(1,'pre_enqueue',None)
        self.assertEqual((requests[0].repository,requests[0].run_id,requests[0].artifact_id),(REPO,10001,40001))
        self.assertEqual(requests[0].digest,body(data,'/artifacts?')['artifacts'][0]['digest'])
        archive=[r for r in exchange.requests if '/actions/artifacts/' in r.target]
        self.assertEqual(len(archive),1);self.assertEqual(archive[0].headers,{})
        self.assertTrue(all(r.host=='api.github.com' for r in exchange.requests))
        self.assertNotIn('synthetic-download',json.dumps(gh.audit))
        gh,exchange=self.github(data);gh.archives=None;gh.pull(1)
        with self.assertRaisesRegex(readers.Unavailable,'artifact_download_reader_unavailable'):
            gh.required_ci(1,'pre_enqueue',None)
        self.assertFalse(any('/actions/artifacts/' in r.target for r in exchange.requests))
        data['http'][key(data,'/actions/artifacts/')][0]['status']=200
        gh,_=self.github(data);gh.pull(1)
        with self.assertRaisesRegex(readers.Unavailable,'artifact_reader_failed'):gh.required_ci(1,'pre_enqueue',None)
        result=self.cli(raw_fixture())
        self.assertNotIn('synthetic-download',json.dumps(result))
        self.assertNotIn('synthetic-download',Path(str(self.db)+'.observer.json').read_text())

    def test_archive_identity_digest_and_single_tested_record(self):
        data=raw_fixture();gh,_=self.github(data);gh.pull(1)
        gh.archives=readers.ConnectorArtifactArchives(lambda **args:dict(artifact_id=999,file_uri={}),
                                                    lambda ref,**bounds:b'')
        with self.assertRaisesRegex(readers.Unavailable,'download_identity'):gh.required_ci(1,'pre_enqueue',None)
        data=raw_fixture();body(data,'/artifacts?')['artifacts'][0]['digest']='sha256:'+'0'*64
        gh,_=self.github(data);gh.pull(1)
        with self.assertRaisesRegex(readers.Unavailable,'digest_mismatch'):gh.required_ci(1,'pre_enqueue',None)
        for duplicate in [False,True]:
            data=raw_fixture();blob=io.BytesIO()
            with zipfile.ZipFile(blob,'w') as z:
                z.writestr('unrelated.txt','synthetic')
                if duplicate:
                    import warnings
                    with warnings.catch_warnings():
                        warnings.simplefilter('ignore',UserWarning)
                        for _ in range(2):z.writestr(adapter.TESTED_RECORD_FILE,TREE+' '+BASE)
            data['archives']['40001']=base64.b64encode(blob.getvalue()).decode()
            body(data,'/artifacts?')['artifacts'][0].update(digest='sha256:'+hashlib.sha256(blob.getvalue()).hexdigest(),size_in_bytes=len(blob.getvalue()))
            gh,_=self.github(data);gh.pull(1)
            with self.assertRaisesRegex(readers.Unavailable,'tested_record_missing_or_ambiguous'):
                gh.required_ci(1,'pre_enqueue',None)
        gh,_=self.github(raw_fixture());gh.pull(1)
        def private_error(**kwargs):raise readers.Unavailable('https://secret.invalid/signed?credential=synthetic')
        gh.archives=readers.ConnectorArtifactArchives(private_error,lambda *args,**kwargs:b'')
        with self.assertRaisesRegex(readers.Unavailable,'^artifact_reader_failed$'):gh.required_ci(1,'pre_enqueue',None)
        data=raw_fixture();body(data,'/artifacts?')['artifacts'][0]['size_in_bytes']=readers.MAX_BODY+1
        gh,exchange=self.github(data);gh.pull(1)
        with self.assertRaisesRegex(readers.Unavailable,'metadata_size_budget'):gh.required_ci(1,'pre_enqueue',None)
        self.assertFalse(any('/actions/artifacts/' in r.target for r in exchange.requests))
        data=raw_fixture();del body(data,'/artifacts?')['artifacts'][0]['digest']
        gh,_=self.github(data);gh.pull(1);self.assertEqual(len(gh.required_ci(1,'pre_enqueue',None)),1)
        self.assertIsNone(next(r['provider_digest'] for r in gh.audit if r.get('operation')=='artifact.archive'))

    def test_admission_deadline_rejects_overrun_from_each_injected_client(self):
        now=[200];data=raw_fixture();gh,exchange=self.github(data);gh.pull(1)
        gh.clock=lambda:now[0];gh.deadline=230
        original=gh.archives
        def late_archive(request):
            blob=original(request);now[0]=231;return blob
        gh.archives=late_archive
        with self.assertRaisesRegex(readers.Unavailable,'artifact_admission_deadline'):
            gh.required_ci(1,'pre_enqueue',None)
        now[0]=200;materialized=[]
        def delayed_download(**args):
            now[0]=231;return dict(artifact_id=40001,file_uri={})
        port=readers.ConnectorArtifactArchives(delayed_download,
            lambda ref,**bounds:materialized.append(ref),clock=lambda:now[0])
        request=readers.ArchiveRequest(REPO,10001,40001,None,readers.MAX_BODY,230)
        with self.assertRaisesRegex(readers.Unavailable,'artifact_admission_deadline'):port(request)
        self.assertEqual(materialized,[])
        now[0]=200;gh,exchange=self.github(data);gh.clock=lambda:now[0];gh.deadline=230
        original_exchange=gh.exchange
        def late_http(request):
            response=original_exchange(request);now[0]=231;return response
        gh.exchange=late_http
        with self.assertRaisesRegex(readers.Unavailable,'http_capture_deadline'):gh.repository()
        now[0]=200;gh,_=self.github(data);board=fixture.RawBoard(data['board'])
        def late_board(operation,arguments):
            result=board(operation,arguments);now[0]=231;return result
        config=core.record(adapter.Config,data['config'])
        transport=services.ServiceTransport(config,gh,readers.MillBoardReads(late_board),readers.AuthorityBoundary(),lambda:now[0])
        source=services.ServiceObservationSource(config,transport,200,1,{})
        _,observations=source.read()
        self.assertEqual(source.evaluated_at,231)
        self.assertIn('service_admission_deadline',source.gaps)
        self.assertEqual(len(board.calls),1)
        self.assertFalse(core.evaluate(observations[0].snapshot,source.policy,231).eligible)
        # A verified private response completing too late is unusable as well.
        now[0]=200;gh,_=self.github(data)
        transport=services.ServiceTransport(config,gh,readers.MillBoardReads(fixture.RawBoard(data['board'])),
                                             readers.AuthorityBoundary(),lambda:now[0])
        source=services.ServiceObservationSource(config,transport,200,1,{})
        source.read()
        class LatePrivate:
            calls=0
            def snapshot(self,request):
                self.calls+=1;now[0]=231;return dict(revocations_complete=True)
        private=LatePrivate();transport.authority=private
        with self.assertRaisesRegex(readers.Unavailable,'service_admission_deadline'):transport._owner()
        self.assertEqual(private.calls,1)
        with self.assertRaisesRegex(readers.Unavailable,'service_admission_deadline'):transport._owner()
        self.assertEqual(private.calls,1)

    def test_restart_lost_ack_duplicate_and_expiry_without_reads(self):
        for crash,code in [('before_commit',71),('after_commit',72)]:
            self.db=self.path/(crash+'.db');data=raw_fixture()
            self.cli(data,crash=crash,code=code)
            recovered=self.cli(data)
            self.assertTrue(recovered['recovered_pending']);self.assertEqual(recovered['http_reads'],0)
            later=self.cli(data,260)
            self.assertEqual(later['http_reads'],0);self.assertEqual(later['delivery_mode'],'cached_capture')
            self.assertEqual(later['checkpoint'],1)


if __name__=='__main__':unittest.main()
