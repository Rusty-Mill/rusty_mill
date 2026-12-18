"""Actual disposable Git capture through bounded archive reads and P2 issuance."""
import copy
from dataclasses import replace
import hashlib
import io
from pathlib import Path
import subprocess
import tempfile
import unittest
import zipfile

import ci_plan
import ci_qualification as capture
import integration_checkout as checkout
from integration_job_evidence import JobEvidenceVerifier, RunEvidence
import integration_readers as readers


class JobEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        def git(*args):
            return subprocess.check_output(['git', *args], cwd=self.root, stderr=subprocess.DEVNULL).decode().strip()
        git('init', '-b', 'main')
        git('config', 'user.email', 'fixture@example.invalid')
        git('config', 'user.name', 'Synthetic')
        workflow = '''name: synthetic
on: pull_request
jobs:
  test:
    name: test (${{ matrix.os }})
    runs-on: ubuntu-latest
    strategy:
      matrix:
        os: [linux, windows]
        shard: [0]
    steps:
      - run: 'true'
  optional:
    if: github.event_name == 'workflow_dispatch'
    runs-on: ubuntu-latest
    steps:
      - run: 'true'
  required-gate:
    needs:
      - test
      - optional
    runs-on: ubuntu-latest
    steps:
      - run: 'true'
'''
        path = self.root / '.github/workflows/ci.yml'
        path.parent.mkdir(parents=True)
        path.write_text(workflow)
        git('add', '.')
        git('commit', '-m', 'base')
        git('switch', '-c', 'topic')
        (self.root / 'topic').write_text('topic')
        git('add', '.')
        git('commit', '-m', 'topic')
        head = git('rev-parse', 'HEAD')
        git('switch', 'main')
        git('merge', '--no-ff', 'topic', '-m', 'synthetic merge')
        self.context = dict(repository=readers.REPO, repository_id=1347460591, workflow_id=343040942,
            workflow='.github/workflows/ci.yml', event='pull_request', provider_head=head, run_id=10, attempt=1)
        work = []
        for job_id, os_name in [(11, 'linux'), (12, 'windows')]:
            item = capture.capture(self.context, key='test', name='test (' + os_name + ')', job_id=job_id, cwd=str(self.root))
            item['matrix'] = dict(os=os_name, shard=0)
            work.append(item)
        work.append(dict(context=self.context, matrix={}, receipt=dict(id=15, key='optional',
            name='optional', mode='planned_out', checkout=None)))
        self.record = dict(schema=checkout.SCHEMA, **self.context, producer_job_id=13,
                           required_keys=['test', 'optional'], jobs=[w['receipt'] for w in work])
        actual = work[0]['receipt']['checkout']
        output = io.BytesIO()
        with zipfile.ZipFile(output, 'w') as archive:
            archive.writestr('tested-tree.txt', actual['tree'] + ' ' + actual['parents'][0] + '\n')
            archive.writestr(checkout.CHECKOUT_FILE, checkout.canonical(self.record))
        self.blob = output.getvalue()
        self.request = checkout.producer_request(self.context, 14, self.blob, self.record)
        jobs = [dict(id=job_id, name=name, run_id=10, run_attempt=1, head_sha=head,
                     status='completed', conclusion='success') for job_id, name in
                [(11, 'test (linux)'), (12, 'test (windows)'), (13, 'required-gate')]]
        jobs.append(dict(jobs[0], id=15, name='optional', conclusion='skipped'))
        expansions = [dict(**{k: w['receipt'][k] for k in ['id', 'key', 'name', 'mode']}, matrix=w['matrix']) for w in work]
        self.proof = RunEvidence(self.request, git('show', 'HEAD:.github/workflows/ci.yml') + '\n',
                                 actual['commit'], actual['tree'], jobs, expansions, work)

    def verify(self, proof=None, request=None, record=None):
        verifier = JobEvidenceVerifier(lambda request: proof or self.proof)
        checkout.ProducerBoundary(verifier).authenticate(request or self.request, record or self.record)

    def test_exact_job_matrix_checkout_attempt_and_uploaded_archive(self):
        calls = []
        def download(**arguments):
            calls.append(arguments)
            return dict(artifact_id=14, file_uri='opaque-disposable-file')
        def materialize(reference, *, max_bytes, deadline):
            self.assertEqual(reference, 'opaque-disposable-file')
            self.assertLessEqual(len(self.blob), max_bytes)
            return self.blob
        bounded = readers.ConnectorArtifactArchives(download, materialize, clock=lambda: 200)
        blob = bounded(readers.ArchiveRequest(readers.REPO, 10, 14, self.request.archive_digest, checkout.MAX_BYTES, 230))
        self.assertEqual('sha256:' + hashlib.sha256(blob).hexdigest(), self.request.archive_digest)
        record, tree, base = checkout.archive_record(blob)
        request = checkout.producer_request(self.context, 14, blob, record)
        self.verify(request=request, record=record)
        self.assertEqual(calls, [dict(repo_full_name=readers.REPO, artifact_id=14)])
        self.assertEqual(record['jobs'][0]['checkout']['tree'], tree)
        self.assertEqual(record['jobs'][0]['checkout']['parents'][0], base)

    def test_absent_or_json_asserted_authentication_cannot_issue(self):
        for verifier in [JobEvidenceVerifier(), JobEvidenceVerifier(lambda request: dict(verified=True))]:
            with self.assertRaises(ValueError):
                checkout.ProducerBoundary(verifier).authenticate(self.request, self.record)

    def test_authenticated_planned_skip_and_contradictory_provider_result(self):
        self.verify()
        proof = copy.deepcopy(self.proof)
        proof.jobs[-1]['conclusion'] = 'success'
        with self.assertRaises(ValueError):
            self.verify(proof)

    def test_wrong_upload_attempt_workflow_matrix_actual_checkout_and_incomplete_work(self):
        for case in ['archive', 'artifact', 'producer', 'attempt', 'workflow', 'matrix', 'checkout', 'inherited', 'missing', 'reuse']:
            with self.subTest(case=case):
                proof = copy.deepcopy(self.proof)
                if case in {'archive', 'artifact', 'producer', 'attempt'}:
                    change = {'archive': dict(archive_digest='sha256:' + '0' * 64),
                              'artifact': dict(artifact_id=99), 'producer': dict(producer_job_id=99),
                              'attempt': dict(attempt=2)}[case]
                    proof = replace(proof, request=replace(self.request, **change))
                if case == 'workflow': proof = replace(proof, workflow=proof.workflow.replace('- test', '- other'))
                if case == 'matrix': proof.work[0]['matrix'] = dict(os='other', shard=0)
                if case == 'checkout': proof.work[0]['receipt']['checkout']['tree'] = '9' * 40
                if case == 'inherited': proof.jobs[0]['run_attempt'] = 0
                if case == 'missing': proof.work.pop()
                if case == 'reuse': proof.work[0]['receipt']['mode'] = 'reused'
                with self.assertRaises(ValueError):
                    self.verify(proof=proof)

    def test_authentic_capture_of_old_checkout_cannot_satisfy_new_provider_head(self):
        context = dict(self.context, provider_head='9' * 40)
        record = copy.deepcopy(self.record)
        record['provider_head'] = context['provider_head']
        actual = record['jobs'][0]['checkout']
        output = io.BytesIO()
        with zipfile.ZipFile(output, 'w') as archive:
            archive.writestr('tested-tree.txt', actual['tree'] + ' ' + actual['parents'][0] + '\n')
            archive.writestr(checkout.CHECKOUT_FILE, checkout.canonical(record))
        request = checkout.producer_request(context, 14, output.getvalue(), record)
        proof = replace(copy.deepcopy(self.proof), request=request)
        for job in proof.jobs:
            job['head_sha'] = context['provider_head']
        for item in proof.work:
            item['context'] = context
        with self.assertRaises(ValueError):
            self.verify(proof, request, record)


if __name__ == '__main__':
    unittest.main()
