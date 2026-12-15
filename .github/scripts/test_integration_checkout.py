"""P2 producer and verifier controls: offline, inert and credential-free."""
import base64
import copy
from dataclasses import replace
import hashlib
import io
import json
from pathlib import Path
import stat
import subprocess
import tempfile
import unittest
import warnings
import zipfile

import ci_plan
import integration_checkout as checkout
import integration_readers as readers
from test_integration_services import raw_fixture, body, key, SyntheticProducerVerifier, ROOT, HEAD, BASE, MERGE, TREE, DH
import integration_service_fixture as fixture


def record(data, artifact='40001'):
    return checkout.archive_record(base64.b64decode(data['archives'][artifact]))[0]


def write_record(data, value, artifact='40001', extra=None):
    blob=io.BytesIO()
    with warnings.catch_warnings():
        warnings.simplefilter('ignore',UserWarning)
        with zipfile.ZipFile(blob,'w') as archive:
            archive.writestr(ci_plan.TESTED_RECORD_FILE,TREE+' '+BASE+'\n')
            archive.writestr(checkout.CHECKOUT_FILE,checkout.canonical(value))
            if extra:archive.writestr(*extra)
    blob=blob.getvalue();data['archives'][artifact]=base64.b64encode(blob).decode()
    body(data,'/actions/runs/10002/artifacts?' if artifact=='40002' else '/artifacts?')['artifacts'][0].update(digest='sha256:'+hashlib.sha256(blob).hexdigest(),size_in_bytes=len(blob))


def github(data, verifier=None):
    exchange=fixture.RawExchange(data['http'])
    gh=readers.GitHubReads(exchange,readers.InjectedAuth('synthetic-no-credential'),1000,1001,42,
        archives=fixture.archives(data,exchange),producer=checkout.ProducerBoundary(verifier))
    gh.pull(1)
    return gh


def advance_attempt(data):
    for contains in ['/workflows/42/runs','/actions/runs/10001']:
        raw=body(data,contains);run=raw['workflow_runs'][0] if 'workflow_runs' in raw else raw
        run['run_attempt']=2
    jobs=data['http'].pop(key(data,'/attempts/1/jobs'))
    for job in jobs[0]['json']['jobs']:job['run_attempt']=2
    data['http']['GET /repos/'+readers.REPO+'/actions/runs/10001/attempts/2/jobs?per_page=100&page=1']=jobs


class CheckoutTests(unittest.TestCase):
    def joined(self,data,verifier=None):
        return github(data,verifier or SyntheticProducerVerifier(data)).required_ci(1,'pre_enqueue',None)

    def test_actual_pr_checkout_is_distinct_from_provider_head_and_current_merge_ref(self):
        data=raw_fixture()
        body(data,'/pulls/1')['merge_commit_sha']=DH  # No corresponding commit response exists.
        row=self.joined(data)[0]
        self.assertEqual(row['head'],HEAD)
        self.assertEqual(row['tested_commit'],MERGE)
        self.assertEqual(row['tested_tree']['parents'],[BASE,HEAD])
        self.assertNotEqual(row['head'],row['tested_commit'])

    def test_no_default_verifier_no_typed_assertion_and_no_cross_call_capability(self):
        data=raw_fixture()
        with self.assertRaisesRegex(readers.Unavailable,'authenticated_producer_unavailable'):
            github(data).required_ci(1,'pre_enqueue',None)
        class Assertion:
            def verify(self,request,manifest,issue):return dict(verified=True)
        with self.assertRaisesRegex(readers.Unavailable,'unverified_producer'):self.joined(data,Assertion())
        class Replayed:
            cached=None
            def verify(self,request,manifest,issue):
                if self.cached is None:self.cached=issue(request)
                return self.cached
        verifier=Replayed();self.joined(data,verifier)
        with self.assertRaisesRegex(readers.Unavailable,'unverified_producer'):self.joined(data,verifier)
        class WrongBinding:
            def verify(self,request,manifest,issue):return issue(replace(request,artifact_id=999))
        with self.assertRaisesRegex(readers.Unavailable,'verification_failed'):self.joined(data,WrongBinding())

    def test_producer_context_checkout_coverage_and_reuse_negatives(self):
        mutations={
            'producer':lambda r:r.update(producer_job_id=999),
            'workflow':lambda r:r.update(workflow='other.yml'),
            'workflow-id':lambda r:r.update(workflow_id=999),
            'repository':lambda r:r.update(repository_id=999),
            'event':lambda r:r.update(event='merge_group'),
            'head':lambda r:r.update(provider_head=DH),
            'attempt':lambda r:r.update(attempt=2),
            'typed-attempt':lambda r:r.update(attempt=True),
            'tree':lambda r:r['jobs'][0]['checkout'].update(tree=DH),
            'parents':lambda r:r['jobs'][0]['checkout']['parents'].reverse(),
            'unexecuted':lambda r:r['jobs'][0].update(checkout=None),
            'omitted-job':lambda r:r['jobs'].pop(),
            'omitted-gate-key':lambda r:r['required_keys'].pop(),
            'duplicate-job':lambda r:r['jobs'].append(copy.deepcopy(r['jobs'][0])),
            'unchecked-reuse':lambda r:r['jobs'][0].update(mode='reused'),
            'unchecked-skip':lambda r:r['jobs'][0].update(mode='planned_out',checkout=None),
        }
        for name,mutate in mutations.items():
            with self.subTest(name=name):
                data=raw_fixture();value=record(data);mutate(value);write_record(data,value)
                with self.assertRaises(readers.Unavailable):self.joined(data)

    def test_authentication_binds_archive_and_manifest_not_just_same_sha(self):
        data=raw_fixture();trusted=SyntheticProducerVerifier(data)
        value=record(data);value['jobs'][0]['name']='different-job'
        body(data,'/attempts/1/jobs')['jobs'][1]['name']='different-job'
        write_record(data,value)
        with self.assertRaisesRegex(readers.Unavailable,'verification_failed'):self.joined(data,trusted)

    def test_full_retry_positive_previous_attempt_and_inherited_job_negative(self):
        data=raw_fixture();trusted=SyntheticProducerVerifier(data);advance_attempt(data)
        with self.assertRaisesRegex(readers.Unavailable,'context_binding'):self.joined(data,trusted)
        value=record(data);value['attempt']=2;write_record(data,value)
        with self.assertRaisesRegex(readers.Unavailable,'verification_failed'):self.joined(data,trusted)
        # Independent verifier fixture now authenticates the second attempt's archive.
        self.assertEqual(self.joined(data)[0]['attempt'],2)
        body(data,'/attempts/2/jobs')['jobs'][1]['run_attempt']=1
        with self.assertRaisesRegex(readers.Unavailable,'job_attempt_binding'):self.joined(data)

    def test_planned_out_requires_provider_skip_and_authenticated_complete_plan(self):
        data=raw_fixture();value=record(data);value['jobs'][0].update(mode='planned_out',checkout=None)
        body(data,'/attempts/1/jobs')['jobs'][1]['conclusion']='skipped'
        write_record(data,value)
        self.assertEqual(len(self.joined(data)),1)
        # A missing matrix leg is unknown even when the parent job key is covered.
        value['jobs'].pop();write_record(data,value)
        with self.assertRaisesRegex(readers.Unavailable,'required_coverage'):self.joined(data)

    def test_complete_matrix_expansions_and_missing_leg(self):
        data=raw_fixture();value=record(data)
        original=next(r for r in value['jobs'] if r['key']=='test')
        leg=copy.deepcopy(original);leg.update(id=90001,name='test (ubuntu, shard 2)')
        value['jobs'].append(leg)
        jobs=body(data,'/attempts/1/jobs')
        job=copy.deepcopy(next(j for j in jobs['jobs'] if j['id']==original['id']))
        job.update(id=leg['id'],name=leg['name']);jobs['jobs'].append(job);jobs['total_count']+=1
        write_record(data,value);self.assertEqual(len(self.joined(data)),1)
        value['jobs'].pop();write_record(data,value)
        with self.assertRaisesRegex(readers.Unavailable,'required_coverage'):self.joined(data)

    def test_merge_group_actual_checkout_must_equal_group_sha(self):
        data=raw_fixture('queued_finality');gh=github(data,SyntheticProducerVerifier(data));group=gh.queue(1)
        self.assertEqual(gh.required_ci(1,'queued_finality',group)[1]['tested_commit'],group['group'])
        value=record(data,'40002');value['jobs'][0]['checkout']['commit']=MERGE
        write_record(data,value,'40002');gh=github(data,SyntheticProducerVerifier(data))
        with self.assertRaisesRegex(readers.Unavailable,'group_commit_binding'):
            gh.required_ci(1,'queued_finality',gh.queue(1))

    def test_allowed_member_symlink_and_duplicate_json_keys_are_rejected(self):
        data=raw_fixture();value=record(data)
        for symlink in [False,True]:
            blob=io.BytesIO()
            with zipfile.ZipFile(blob,'w') as z:
                z.writestr(ci_plan.TESTED_RECORD_FILE,TREE+' '+BASE)
                info=zipfile.ZipInfo(checkout.CHECKOUT_FILE)
                if symlink:info.external_attr=(stat.S_IFLNK|0o777)<<16
                payload=checkout.canonical(value)
                if not symlink:payload=b'{"schema":"duplicate",'+payload[1:]
                z.writestr(info,payload)
            with self.assertRaisesRegex(ValueError,'unsafe_member' if symlink else 'duplicate_json_key'):
                checkout.archive_record(blob.getvalue())

    def test_duplicate_expired_unsafe_or_legacy_archive_unknown(self):
        for change in ['duplicate-artifact','expired','traversal','symlink','duplicate-member','legacy']:
            with self.subTest(change=change):
                data=raw_fixture();artifacts=body(data,'/artifacts?')
                if change=='duplicate-artifact':
                    other=copy.deepcopy(artifacts['artifacts'][0]);other['id']=999
                    artifacts['artifacts'].append(other);artifacts['total_count']=2
                elif change=='expired':artifacts['artifacts'][0]['expired']=True
                elif change=='legacy':
                    blob=io.BytesIO()
                    with zipfile.ZipFile(blob,'w') as z:z.writestr(ci_plan.TESTED_RECORD_FILE,TREE+' '+BASE)
                    raw=blob.getvalue();data['archives']['40001']=base64.b64encode(raw).decode()
                    artifacts['artifacts'][0].update(digest='sha256:'+hashlib.sha256(raw).hexdigest(),size_in_bytes=len(raw))
                else:
                    extra={'traversal':('../unsafe','x'), 'duplicate-member':(checkout.CHECKOUT_FILE,'{}')}
                    info=zipfile.ZipInfo('link');info.external_attr=(stat.S_IFLNK|0o777)<<16
                    write_record(data,record(data),extra=extra.get(change,(info,'target')))
                with self.assertRaises(readers.Unavailable):self.joined(data)

    def test_newer_failed_pending_or_attempt_advance_cannot_use_green(self):
        for status in ['failure','pending']:
            data=raw_fixture();runs=body(data,'/workflows/42/runs')
            newer=copy.deepcopy(runs['workflow_runs'][0]);newer.update(id=10002,run_number=11,check_suite_id=999,
                status='completed' if status=='failure' else 'in_progress',conclusion=status)
            runs['workflow_runs'].append(newer);runs['total_count']=2
            with self.assertRaisesRegex(readers.Unavailable,'old_gate_newer'):self.joined(data)
        data=raw_fixture();run=body(data,'/actions/runs/10001')
        data['http'][key(data,'/actions/runs/10001')].append(dict(json={**run,'run_attempt':2}))
        with self.assertRaisesRegex(readers.Unavailable,'advanced_during'):self.joined(data)
        data=raw_fixture();k=key(data,'/workflows/42/runs');later=copy.deepcopy(data['http'][k][0])
        later['json']['workflow_runs'][0].update(id=10002,run_number=11,status='in_progress')
        data['http'][k].append(later)
        with self.assertRaisesRegex(readers.Unavailable,'advanced_during'):self.joined(data)

    def test_clean_actual_git_checkout_tree_and_ordered_parents(self):
        with tempfile.TemporaryDirectory() as temp:
            def git(*args):
                return subprocess.run(['git',*args],cwd=temp,check=True,capture_output=True,text=True).stdout.strip()
            git('init','-b','main');git('config','user.email','fixture@example.invalid');git('config','user.name','Synthetic')
            path=Path(temp)/'base';path.write_text('base');git('add','.');git('commit','-m','base');base=git('rev-parse','HEAD')
            git('switch','-c','topic');(Path(temp)/'topic').write_text('topic');git('add','.');git('commit','-m','topic');head=git('rev-parse','HEAD')
            git('switch','main');git('merge','--no-ff','topic','-m','synthetic merge')
            actual=ci_plan.tested_checkout(temp)
            self.assertEqual(actual,dict(commit=git('rev-parse','HEAD'),tree=git('rev-parse','HEAD^{tree}'),parents=[base,head]))
            self.assertEqual(ci_plan.tested_record(cwd=temp),actual['tree']+' '+base)
            path.write_text('dirty')
            with self.assertRaisesRegex(ValueError,'dirty'):ci_plan.tested_checkout(temp)
            git('reset','--hard','HEAD');(Path(temp)/'untracked').write_text('x')
            with self.assertRaisesRegex(ValueError,'dirty'):ci_plan.tested_checkout(temp)

    def test_gate_dependency_parser_reads_existing_workflow_and_fails_unknown(self):
        keys=ci_plan.required_job_keys((ROOT/'.github/workflows/ci.yml').read_text())
        self.assertIn('plan',keys);self.assertIn('test',keys);self.assertNotIn('required-gate',keys)
        with self.assertRaisesRegex(ValueError,'unavailable'):ci_plan.required_job_keys('required-gate: {}')

    def test_gate_dependency_parser_consumes_complete_disposable_lists(self):
        entries = "      - fmt\n      - plan-tests\n      - test"
        endings = {
            'eof': '',
            'newline-eof': '\n',
            'sibling-property': '\n    runs-on: ubuntu-latest\n',
            'next-job': '\n  later:\n    needs: [unrelated]\n',
            'comments-and-blanks': '\n\n    # end of declaration\n    runs-on: ubuntu-latest\n',
        }
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / 'ci.yml'
            for name, ending in endings.items():
                with self.subTest(name=name):
                    path.write_text('jobs:\n  required-gate:\n    needs:\n' + entries + ending)
                    self.assertEqual(ci_plan.required_job_keys(path.read_text()), ['fmt', 'plan-tests', 'test'])
            path.write_text('jobs:\n  required-gate:\n    needs:\n      - fmt\n'
                            '      # another required dependency follows\n\n      - test\n')
            self.assertEqual(ci_plan.required_job_keys(path.read_text()), ['fmt', 'test'])

    def test_gate_dependency_parser_refuses_malformed_or_unsupported_suffixes(self):
        suffixes = {
            'quoted-item': "      - 'test'\n",
            'flow-item': '      - [test]\n',
            'mapping-item': '      - test: value\n',
            'expression-item': '      - ${{ inputs.job }}\n',
            'alias-item': '      - *required\n',
            'anchor-item': '      - &required test\n',
            'inline-comment': '      - test # unsupported scalar syntax\n',
            'scalar-continuation': '        continued-value\n',
            'scalar-continuation-after-comment': '\n      # comment\n        continued-value\n',
            'wrong-indentation': '     - test\n',
            'nested-list': '        - test\n',
            'dedented-list': '    - test\n',
            'tab-indentation': '\t- test\n',
            'missing-list-marker': '      test\n',
            'empty-list-item': '      -\n',
            'unterminated-quote': '      - "test',
            'trailing-garbage': '      - test unexpected\n',
            'duplicate-block-declaration': '    needs:\n      - test\n',
            'duplicate-inline-declaration': '    needs: [test]',
        }
        prefix = 'jobs:\n  required-gate:\n    needs:\n      - fmt\n      - plan-tests\n'
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / 'ci.yml'
            for name, suffix in suffixes.items():
                for ending in ['', '\n    runs-on: ubuntu-latest\n']:
                    with self.subTest(name=name, ending=ending):
                        path.write_text(prefix + suffix + ending)
                        with self.assertRaisesRegex(ValueError, 'required_job_keys_unavailable'):
                            ci_plan.required_job_keys(path.read_text())

    def test_gate_dependency_parser_refuses_empty_inline_duplicate_and_ambiguous_declarations(self):
        declarations = [
            'jobs:\n  required-gate:\n    needs:\n    runs-on: ubuntu-latest\n',
            'jobs:\n  required-gate:\n    needs: [fmt, test]\n',
            'jobs:\n  required-gate:\n    needs:\n      - fmt\n      - fmt\n',
            ('jobs:\n  required-gate:\n    needs:\n      - fmt\n'
             '    runs-on: ubuntu-latest\n    needs:\n      - test\n'),
            ('jobs:\n  required-gate:\n    needs:\n      - fmt\n'
             '  required-gate:\n    needs:\n      - test\n'),
        ]
        for source in declarations:
            with self.subTest(source=source):
                with self.assertRaisesRegex(ValueError, 'required_job_keys_(unavailable|duplicate)'):
                    ci_plan.required_job_keys(source)


if __name__=='__main__':unittest.main()
