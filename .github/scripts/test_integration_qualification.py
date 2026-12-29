"""Qualification entry-point controls with disposable stores and fake ports only."""
import base64
import copy
from dataclasses import replace
import hashlib
import io
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import tempfile
import unittest
from unittest import mock
import zipfile

import ci_plan
import ci_qualification as ci
import integration_advisory as advisory
import integration_checkout as checkout
import integration_qualification as qualification
import integration_readers as readers
import integration_replay as core
import integration_service_fixture as fake
from test_integration_advisory import FIXTURES
from test_integration_checkout import write_record
from test_integration_services import ROOT, body


def fixture():
    """Rebind sealed synthetic data to the fixed repo profile, never live facts."""
    bundle = advisory.sealed_fixture(FIXTURES)
    def pin(value):
        if isinstance(value, dict):
            return {k.replace('/workflows/42/', '/workflows/343040942/'):
                    v if k == 'total_count' else pin(v) for k, v in value.items()}
        if isinstance(value, list):
            return [pin(v) for v in value]
        if type(value) is int:
            return {1000: 1347460591, 1001: 15368, 42: 343040942}.get(value, value)
        return value
    data, owner = pin(bundle['capture.json']), pin(bundle['owner.json'])
    for key, encoded in data['archives'].items():
        record, tree, base = checkout.archive_record(base64.b64decode(encoded))
        record = pin(record)
        output = io.BytesIO()
        with zipfile.ZipFile(output, 'w') as archive:
            archive.writestr(zipfile.ZipInfo('tested-tree.txt', (1980, 1, 1, 0, 0, 0)), tree + ' ' + base + '\n')
            archive.writestr(zipfile.ZipInfo(checkout.CHECKOUT_FILE, (1980, 1, 1, 0, 0, 0)), checkout.canonical(record))
        blob = output.getvalue()
        data['archives'][key] = base64.b64encode(blob).decode()
        artifact_replies = next(v for k, v in data['http'].items() if '/actions/runs/10001/artifacts?' in k)
        for reply in artifact_replies:
            for artifact in reply['json']['artifacts']:
                if str(artifact['id']) == key:
                    artifact.update(size_in_bytes=len(blob), digest='sha256:' + hashlib.sha256(blob).hexdigest())
    p = data['board_projections'][0]
    profile = qualification.Profile(1, 101, p['card_id'], 'a' * 40, 'b' * 40,
        ('reviewer',), 'owner', 'integration-observe', 1, owner['epoch'])
    github = readers.GitHubReads(fake.RawExchange(data['http']), readers.InjectedAuth('synthetic-no-credential'),
                                1347460591, 15368, 343040942)
    owner['hold_coverage']['reviews'] = core.digest(github.reviews(1))
    return profile, data, owner


def ports(data, owner):
    exchange = fake.RawExchange(data['http'])
    positions = [0]
    def project(arguments):
        index = min(positions[0], len(data['board_projections']) - 1)
        positions[0] += 1
        return data['board_projections'][index]
    result = qualification.ReadPorts(exchange, readers.InjectedAuth('synthetic-no-credential'),
        fake.RawBoard(data['board']), project, lambda request: owner,
        fake.archives(data, exchange), checkout.ProducerBoundary(fake.RawProducerVerifier(data)))
    return result, exchange


def inventory(directory):
    """Compare bytes, identity and write times, including every existing sidecar."""
    return {path.name: (path.read_bytes(), path.stat().st_ino, path.stat().st_mtime_ns)
            for path in directory.iterdir()}


def changed_profiles():
    return [dict(pr=2), dict(pr_id=102), dict(card_id='33333333-3333-4333-8333-333333333333'),
            dict(head='9' * 40), dict(base='8' * 40), dict(reviewers=('other',)), dict(owner='other'),
            dict(audience='other'), dict(policy_revision=2),
            dict(epoch='00000000-0000-0000-0000-000000000003')]


class QualificationTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.directory = Path(self.temp.name)
        self.db = self.directory / 'shadow.db'
        self.profile, self.data, self.owner = fixture()
        # No positive or negative case can connect to a service, even by mistake.
        self.network = mock.patch.object(socket, 'create_connection', side_effect=AssertionError('network forbidden'))
        self.network.start()
        self.addCleanup(self.network.stop)

    def run_entry(self, *, profile=None, data=None, owner=None, at=200, capture='qualification-synthetic', **kw):
        injected, exchange = ports(data or self.data, owner or self.owner)
        result = qualification.invoke(profile or self.profile, self.db, capture,
            ports=injected, clock=lambda: at, enabled=True, opt_in=True, once=True, **kw)
        return result, exchange

    def crash_entry(self, crash, at=200, capture="qualification-synthetic"):
        script = '''import sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from test_integration_qualification import fixture, ports
import integration_qualification as q
p, d, o = fixture()
q.invoke(p, Path(sys.argv[2]), sys.argv[5], ports=ports(d, o)[0],
         clock=lambda: int(sys.argv[4]), enabled=True, opt_in=True, once=True, crash=sys.argv[3])
'''
        child = subprocess.run([sys.executable, '-c', script, str(ROOT / '.github/scripts'),
            str(self.db), crash, str(at), capture], capture_output=True)
        self.assertEqual(child.returncode, 71 if crash == 'before_commit' else 72, child.stderr)

    def assert_binding_refusal(self, profile=None, capture='qualification-synthetic'):
        injected, exchange = ports(self.data, self.owner)
        before = inventory(self.db.parent)
        with mock.patch.object(qualification.advisory, 'compose', side_effect=AssertionError('rendered')):
            with mock.patch.object(qualification.services, 'ServiceObservationSource', side_effect=AssertionError('source read')):
                with mock.patch.object(qualification.adapter.shadow, 'ShadowLedger', side_effect=AssertionError('ledger opened')):
                    with self.assertRaisesRegex(ValueError, '(binding|scope)_mismatch'):
                        qualification.invoke(profile or self.profile, self.db, capture, ports=injected,
                            clock=lambda: 200, enabled=True, opt_in=True, once=True)
        self.assertEqual(exchange.calls, [])
        self.assertEqual(inventory(self.db.parent), before)

    def test_default_off_has_no_network_clock_or_local_writes(self):
        with mock.patch.object(qualification, '_private_store', side_effect=AssertionError('write')):
            result = qualification.invoke(None, self.db, '', clock=lambda: self.fail('clock'))
        self.assertEqual(result['activation'], 'disabled')
        self.assertEqual(list(self.directory.iterdir()), [])

    def test_opt_in_and_missing_ports_refuse_before_writes(self):
        for kw in [{}, dict(opt_in=True), dict(opt_in=True, once=True)]:
            with self.subTest(kw=kw), self.assertRaises(ValueError):
                qualification.invoke(self.profile, self.db, 'x', clock=lambda: 200, enabled=True, **kw)
        self.assertEqual(list(self.directory.iterdir()), [])

    def test_complete_duplicate_restart_stale_and_private_inventory(self):
        report, exchange = self.run_entry()
        self.assertEqual(report['rows'][0]['next_action'], 'evidence supports human review')
        self.assertFalse(report['fixture_only'])
        self.assertEqual(report['rows'][0]['queue_entry_attribution'], 'UNKNOWN')
        self.assertEqual(report['rows'][0]['protected_group_attribution'], 'UNKNOWN')
        again, new_exchange = self.run_entry()
        self.assertEqual(again, report)
        self.assertEqual(new_exchange.calls, [])
        stale, _ = self.run_entry(at=300)
        self.assertEqual(stale['rows'][0]['next_action'], 'evidence missing/stale')
        for path in self.directory.iterdir():
            self.assertEqual(path.stat().st_mode & 0o077, 0)
        self.assertTrue(exchange.calls)
        self.assertTrue(all(r.method == 'GET' or
            (r.method == 'POST' and json.loads(r.body)['query'] == readers.THREAD_QUERY) for r in exchange.requests))
        self.assertNotIn('synthetic-no-credential', core.canonical(report))

    def test_exact_head_base_and_pr_identity_and_scope(self):
        for changes in [dict(head='9' * 40), dict(base='9' * 40), dict(pr_id=102),
                        dict(pr=2), dict(card_id='33333333-3333-4333-8333-333333333333'),
                        dict(owner='other'), dict(reviewers=('other',)), dict(epoch='00000000-0000-0000-0000-000000000003')]:
            with self.subTest(changes=changes), tempfile.TemporaryDirectory() as directory:
                self.db = Path(directory) / 'shadow.db'
                report, _ = self.run_entry(profile=replace(self.profile, **changes))
                self.assertNotEqual(report['rows'][0]['next_action'], 'evidence supports human review')

    def test_missing_partial_stale_expired_revoked_and_contradictory_owner(self):
        cases = [dict(revocations_complete=False), dict(holds_complete=False), dict(repository_id=1),
                 dict(sequence=0), dict(owner='other')]
        for changes in cases + [{'authorization': dict(self.owner['authorization'], **c)} for c in
                               [dict(revoked=True), dict(expires_at=199), dict(issued_at=201)]]:
            with self.subTest(changes=changes), tempfile.TemporaryDirectory() as directory:
                self.db = Path(directory) / 'shadow.db'
                report, _ = self.run_entry(owner=dict(self.owner, **changes))
                self.assertEqual(report['rows'][0]['next_action'], 'evidence missing/stale')

    def test_partial_projection_dependency_and_changed_revision_fence(self):
        for mutation in ['partial', 'missing', 'dependency', 'fence']:
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as directory:
                self.db = Path(directory) / 'shadow.db'
                data = copy.deepcopy(self.data)
                if mutation == 'partial': data['board_projections'][0]['complete'] = False
                if mutation == 'missing': data['board_projections'][0].pop('history')
                if mutation == 'dependency': body(data, '/pulls/901')['head']['sha'] = '9' * 40
                if mutation == 'fence':
                    data['board_projections'].append(dict(data['board_projections'][0], revision=2))
                report, _ = self.run_entry(data=data)
                self.assertEqual(report['rows'][0]['next_action'], 'evidence missing/stale')

    def test_producer_absent_stays_unknown_even_with_complete_legacy_metadata(self):
        injected, _ = ports(self.data, self.owner)
        report = qualification.invoke(self.profile, self.db, 'no-producer',
            ports=replace(injected, producer=None), clock=lambda: 200, enabled=True, opt_in=True, once=True)
        self.assertEqual(report['rows'][0]['next_action'], 'evidence missing/stale')

    def test_wrong_ci_context_job_attempt_checkout_archive_and_incomplete_work(self):
        for case in ['workflow', 'event', 'head', 'job', 'attempt', 'checkout', 'artifact', 'incomplete', 'ancestry', 'reuse']:
            with self.subTest(case=case), tempfile.TemporaryDirectory() as directory:
                self.db = Path(directory) / 'shadow.db'
                data = copy.deepcopy(self.data)
                if case in {'workflow', 'event', 'head'}:
                    run = body(data, '/actions/runs/10001')
                    run[{'workflow': 'workflow_id', 'event': 'event', 'head': 'head_sha'}[case]] = {
                        'workflow': 1, 'event': 'workflow_dispatch', 'head': '9' * 40}[case]
                elif case in {'job', 'attempt', 'incomplete'}:
                    jobs = body(data, '/attempts/1/jobs')
                    if case == 'incomplete':
                        jobs['jobs'].pop(0)
                        jobs['total_count'] -= 1
                    else:
                        jobs['jobs'][0]['name' if case == 'job' else 'run_attempt'] = 'wrong' if case == 'job' else 2
                elif case == 'artifact':
                    body(data, '/artifacts?')['artifacts'][0]['expired'] = True
                elif case == 'ancestry':
                    body(data, '/git/commits/' + 'c' * 40)['parents'].reverse()
                else:
                    record = checkout.archive_record(base64.b64decode(data['archives']['40001']))[0]
                    if case == 'checkout': record['jobs'][0]['checkout']['commit'] = '9' * 40
                    if case == 'reuse': record['jobs'][0]['mode'] = 'reused'
                    write_record(data, record)
                report, _ = self.run_entry(data=data)
                self.assertNotEqual(report['rows'][0]['next_action'], 'evidence supports human review')

    def test_crash_recovery_through_entry_point(self):
        expected, _ = self.run_entry()
        for crash in ['before_commit', 'after_commit']:
            with self.subTest(crash=crash), tempfile.TemporaryDirectory() as directory:
                self.db = Path(directory) / 'shadow.db'
                self.crash_entry(crash)
                recovered, exchange = self.run_entry()
                self.assertEqual(recovered, expected)
                self.assertEqual(exchange.calls, [])

    def test_conflict_and_old_floor_are_not_positive(self):
        self.run_entry()
        changed = copy.deepcopy(self.data)
        body(changed, '/pulls/1')['draft'] = True
        # The operation fingerprint is identical, so duplicate delivery reads no
        # mutable service data; a NEW capture is mandatory for fresh observations.
        report, _ = self.run_entry(data=changed, capture='next-capture')
        self.assertNotEqual(report['rows'][0]['next_action'], 'evidence supports human review')
        checkpoint = Path(str(self.db) + '.observer.json')
        state = json.loads(checkpoint.read_text())
        state['owner_floor'] = 5
        checkpoint.write_text(core.canonical(state))
        report, _ = self.run_entry(capture='old-floor')
        self.assertEqual(report['rows'][0]['next_action'], 'evidence missing/stale')

    def test_cached_delivery_requires_every_active_profile_pin(self):
        self.run_entry()
        for changes in changed_profiles():
            with self.subTest(changes=changes):
                self.assert_binding_refusal(profile=replace(self.profile, **changes))
        matched, exchange = self.run_entry()
        self.assertEqual(matched['rows'][0]['next_action'], 'evidence supports human review')
        self.assertEqual(exchange.calls, [])

    def test_pending_profile_and_capture_mismatch_preserves_both_crash_boundaries(self):
        expected, _ = self.run_entry()
        for crash in ['before_commit', 'after_commit']:
            with self.subTest(crash=crash), tempfile.TemporaryDirectory() as directory:
                self.db = Path(directory) / 'shadow.db'
                self.crash_entry(crash)
                for changes in changed_profiles():
                    with self.subTest(changes=changes):
                        self.assert_binding_refusal(profile=replace(self.profile, **changes))
                self.assert_binding_refusal(capture='another-capture')
                # Refused changes must not consume the original delivery or its
                # floors; matching recovery still returns exactly the original.
                recovered, exchange = self.run_entry()
                self.assertEqual(recovered, expected)
                self.assertEqual(exchange.calls, [])

    def test_checkpoint_capture_boundary_and_duplicate_is_not_fresh(self):
        for number in range(qualification.adapter.MAX_CAPTURES):
            report, exchange = self.run_entry(capture='bounded-' + str(number))
            self.assertTrue(exchange.calls)
            self.assertEqual(report['rows'][0]['next_action'], 'evidence supports human review')
        checkpoint = Path(str(self.db) + '.observer.json')
        self.assertEqual(len(json.loads(checkpoint.read_text())['frames']), qualification.adapter.MAX_CAPTURES)
        before = inventory(self.db.parent)
        injected, exchange = ports(self.data, self.owner)
        with mock.patch.object(qualification.services, 'ServiceObservationSource', side_effect=AssertionError('source read')):
            with self.assertRaisesRegex(ValueError, 'checkpoint_retention_full'):
                qualification.invoke(self.profile, self.db, 'bounded-' + str(qualification.adapter.MAX_CAPTURES), ports=injected,
                    clock=lambda: 200, enabled=True, opt_in=True, once=True)
        self.assertEqual(exchange.calls, [])
        self.assertEqual(inventory(self.db.parent), before)
        # A retained duplicate still works at capacity, but revocation/freshness
        # is not re-read and stale captured evidence cannot become a fresh pass.
        stale, exchange = self.run_entry(capture='bounded-' + str(qualification.adapter.MAX_CAPTURES - 1), at=300,
            owner=dict(self.owner, authorization=dict(self.owner['authorization'], revoked=True)))
        self.assertEqual(exchange.calls, [])
        self.assertEqual(stale['rows'][0]['next_action'], 'evidence missing/stale')
        self.assertEqual(len(json.loads(checkpoint.read_text())['frames']), qualification.adapter.MAX_CAPTURES)

    def test_504_fresh_captures_across_seven_day_sampling_window(self):
        checkpoint = Path(str(self.db) + '.observer.json')
        for number in range(504):
            at = 200 + number * 20 * 60
            capture = 'seven-day-' + str(number)
            # Keep immutable historical provider evidence unchanged; current
            # owner revocation/expiry must block, not stop fresh capture storage.
            owner = copy.deepcopy(self.owner)
            if number > 0:
                owner['authorization']['revoked'] = True
            if number in {125, 375}:
                self.crash_entry('before_commit' if number == 125 else 'after_commit', at, capture)
                report, exchange = self.run_entry(at=at, capture=capture, owner=owner)
                self.assertEqual(exchange.calls, [])  # exact pending recovery
            else:
                report, exchange = self.run_entry(at=at, capture=capture, owner=owner)
                self.assertTrue(exchange.calls)  # a fresh read, not cached delivery
            if number == 0:
                self.assertEqual(report['rows'][0]['next_action'], 'evidence supports human review')
            else:
                self.assertNotEqual(report['rows'][0]['next_action'], 'evidence supports human review')
            if number in {125, 255, 375, 503}:
                duplicate, duplicate_exchange = self.run_entry(at=at, capture=capture, owner=owner)
                self.assertEqual(duplicate_exchange.calls, [])
                self.assertEqual(duplicate, report)
        state = json.loads(checkpoint.read_text())
        self.assertEqual(len(state['frames']), 504)
        self.assertTrue(all(frame['source_receipts'] for frame in state['frames'].values()))
        self.assertEqual(state['card_floor'], 1)
        self.assertGreaterEqual(state['owner_floor'], 1)
        before = inventory(self.db.parent)
        with self.assertRaisesRegex(ValueError, 'observer_clock_rollback'):
            self.run_entry(at=200, capture='rollback-after-seven-days')
        self.assertEqual(inventory(self.db.parent), before)
        self.assert_binding_refusal(profile=replace(self.profile, policy_revision=2), capture='seven-day-503')

    def test_trusted_profile_absent_identity_and_invalid_pins(self):
        for changes in [dict(pr_id=0), dict(card_id='1824'), dict(head='short'), dict(reviewers=()),
                        dict(owner=''), dict(policy_revision=0)]:
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                self.run_entry(profile=replace(self.profile, **changes))
        self.assertEqual(list(self.directory.iterdir()), [])

    def test_symlink_hardlink_and_public_directory_refuse(self):
        self.directory.chmod(0o755)
        with self.assertRaisesRegex(ValueError, 'private_directory'):
            self.run_entry()
        self.directory.chmod(0o700)
        other = self.directory / 'other'
        other.touch(mode=0o600)
        self.db.symlink_to(other)
        with self.assertRaises(ValueError): self.run_entry()
        self.db.unlink()
        os.link(other, self.db)
        with self.assertRaises(ValueError): self.run_entry()

    def test_remote_mutation_denied_independent_of_enabled_or_dry_run(self):
        github = qualification._PinnedGitHub(self.profile, ports(self.data, self.owner)[0])
        for target, query in [('/graphql', 'mutation { mergePullRequest }'),
                              ('/repos/' + readers.REPO + '/issues/1/comments', None),
                              ('/repos/other/repo', None), ('https://evil.invalid/x', None)]:
            with self.subTest(target=target), self.assertRaises(readers.Unavailable):
                github._request(target, query=query, variables={})
        self.assertEqual(github.exchange.calls, [])
        self.assertEqual(set(qualification.ReadPorts.__dataclass_fields__),
            {'exchange', 'auth', 'card', 'projection', 'current', 'archives', 'producer'})


class CiQualificationTests(unittest.TestCase):
    def test_capture_uses_actual_clean_git_work_boundary(self):
        _, data, _ = fixture()
        record = checkout.archive_record(base64.b64decode(data['archives']['40001']))[0]
        context = {k: record[k] for k in ['repository', 'repository_id', 'workflow_id', 'workflow',
                                         'event', 'provider_head', 'run_id', 'attempt']}
        with tempfile.TemporaryDirectory() as directory:
            def git(*args):
                return subprocess.check_output(['git', *args], cwd=directory, stderr=subprocess.DEVNULL).decode().strip()
            git('init', '-b', 'main')
            git('config', 'user.email', 'fixture@example.invalid')
            git('config', 'user.name', 'Synthetic')
            (Path(directory) / 'base').write_text('base')
            git('add', '.')
            git('commit', '-m', 'base')
            base = git('rev-parse', 'HEAD')
            git('switch', '-c', 'topic')
            (Path(directory) / 'topic').write_text('topic')
            git('add', '.')
            git('commit', '-m', 'topic')
            head = git('rev-parse', 'HEAD')
            git('switch', 'main')
            git('merge', '--no-ff', 'topic', '-m', 'synthetic merge')
            fact = ci.capture(context, key='test', name='test (linux)', job_id=123, cwd=directory)
            self.assertEqual(fact['receipt']['checkout'], dict(commit=git('rev-parse', 'HEAD'),
                tree=git('rev-parse', 'HEAD^{tree}'), parents=[base, head]))
            (Path(directory) / 'base').write_text('dirty')
            with self.assertRaisesRegex(ValueError, 'dirty'):
                ci.capture(context, key='test', name='test (linux)', job_id=123, cwd=directory)

    def test_workflow_hooks_only_and_default_off_cli(self):
        workflow = (ROOT / '.github/workflows/ci.yml').read_text()
        pattern = r"      - name: Qualification [^\n]+\n        if: env\.RUSTY_MILL_QUALIFICATION == 'true'\n        shell: bash\n        run: python3 \.github/scripts/ci_qualification.py [^\n]+\n"
        stripped, count = re.subn(pattern, '', workflow)
        self.assertGreater(count, len(ci_plan.required_job_keys(workflow)))
        stripped = stripped.replace("  # Source-only qualification switch; never sourced from vars, inputs or events.\n  RUSTY_MILL_QUALIFICATION: 'false'\n", '')
        stripped = stripped.replace('      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1\n        if: env.RUSTY_MILL_QUALIFICATION == \'true\'\n', '')
        # SHA256 of ci.yml with the qualification hooks stripped; re-pinned when ci.yml changes (last: the taiki-e/install-action bump to 2.91.7; before that: the waiting-on-you planner test step, card #1870; before that: the two Let Em Loose "Decision ids" steps removed, card #1712; before that: the board page's staging copies only the fetched fonts and a packaging test, card #2001; before that: the rb_env FR-008 banned-nondeterminism step, card #1913; before that: the GPU golden step on software Vulkan, card #1891; before that: the rusty_ui routing fixtures in the rusty_render wasm test step, card #1890; before that: the board page's accessibility mirror test step, card #1835; before that the rb_env determinism steps in the replay-viewer job, card #1345; the taiki-e/install-action bump to 2.91.3; before that: before that the builder witness real-gateway steps, #1382 stage A; before that the board page's fonts shipped beside the wasm, card #1834; before that the WebGPU rung steps of the web wasm32 job, card #1834; before that the UI SDK consumer steps, card #1861; before that the #1320 stage-1 lib test step, #1806; before that the render budget job, card #1844; before that the
        # rusty_render wasm test step, card #1841; before that pristine base 3e8cff462dc439a1acb8df9f45d003a483c7c137). Works in the
        # ordinary shallow plan-tests checkout without a fetch or remote read.
        self.assertEqual(hashlib.sha256(stripped.encode()).hexdigest(),
                         'fdb010af6769f00d04e0c23620ec73a6ba6eb9e8fec2d3940bd0c81d3e9c8753')
        self.assertFalse(ci.ENABLED)
        with tempfile.TemporaryDirectory() as directory:
            for phase in ['capture', 'aggregate']:
                result = subprocess.run([sys.executable, str(ROOT / '.github/scripts/ci_qualification.py'),
                    phase, '--job-key', 'test'], cwd=directory, capture_output=True)
                self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(list(Path(directory).iterdir()), [])

    def test_aggregate_requires_independent_producer_and_exact_attempt(self):
        _, data, _ = fixture()
        blob = base64.b64decode(data['archives']['40001'])
        record, _, _ = checkout.archive_record(blob)
        context = {k: record[k] for k in ['repository', 'repository_id', 'workflow_id', 'workflow',
                                         'event', 'provider_head', 'run_id', 'attempt']}
        captures = [dict(context=context, receipt=r) for r in record['jobs'] if r['mode'] == 'executed']
        planned = [r for r in record['jobs'] if r['mode'] == 'planned_out']
        jobs = body(data, '/actions/runs/10001/attempts/1/jobs')['jobs']
        gate = next(j for j in jobs if j['id'] == record['producer_job_id'])
        args = dict(jobs=jobs, gate=gate, planned_out=planned,
            workflow=(ROOT / '.github/workflows/ci.yml').read_text(), artifact_id=40001)
        with self.assertRaisesRegex(ValueError, 'authenticated_producer_unavailable'):
            ci.aggregate(context, captures, **args)
        verified = ci.aggregate(context, captures,
            producer=checkout.ProducerBoundary(fake.RawProducerVerifier(data)), **args)
        self.assertEqual(verified, blob)
        # Exact bytes, archive identity, full matrix and attempt are bound by
        # the existing synthetic verifier; a different artifact cannot borrow it.
        with self.assertRaisesRegex(ValueError, 'verification_failed'):
            ci.aggregate(context, captures, producer=checkout.ProducerBoundary(fake.RawProducerVerifier(data)),
                         **dict(args, artifact_id=40002))
        changed = copy.deepcopy(captures)
        changed[0]['context'] = dict(context, attempt=2)
        with self.assertRaisesRegex(ValueError, 'attempt_binding'):
            ci.aggregate(context, changed, **args)


if __name__ == '__main__':
    unittest.main()
