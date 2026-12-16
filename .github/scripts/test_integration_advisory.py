"""Sealed offline P4 entry-point checks; every exchange is a fake port."""
import base64
import copy
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import integration_advisory as advisory
import integration_replay as core
import integration_readers as readers
from test_integration_services import ROOT, body

FIXTURES = ROOT / 'docs/integration-observe/p4'


def write_bundle(directory, data, owner):
    directory.mkdir(parents=True, exist_ok=True)
    for name, value in [('capture.json', data), ('owner.json', owner)]:
        (directory / name).write_text(core.canonical(value) + '\n')
    seal = dict(version=1, fixture_only=True, sha256={
        name: hashlib.sha256((directory / name).read_bytes()).hexdigest()
        for name in ['capture.json', 'owner.json']})
    (directory / 'seal.json').write_text(core.canonical(seal))
    return directory


def variants():
    """Deterministic negative controls derived from the sealed base, never labels."""
    bundle = advisory.sealed_fixture(FIXTURES)
    data, owner = bundle['capture.json'], bundle['owner.json']
    cases = []
    def add(name, mutate, action='evidence missing/stale'):
        d, o = copy.deepcopy(data), copy.deepcopy(owner)
        mutate(d, o)
        cases.append((name, d, o, action))
    add('complete', lambda d, o: None, 'evidence supports human review')
    add('draft', lambda d, o: body(d, '/pulls/1').update(draft=True), 'blocked')
    add('revoked', lambda d, o: o['authorization'].update(revoked=True))
    add('revocation_coverage_missing', lambda d, o: o.update(revocations_complete=False))
    add('partial_board', lambda d, o: d['board_projections'][0].update(complete=False))
    add('wrong_head', lambda d, o: body(d, '/pulls/1')['head'].update(sha='9' * 40))
    add('wrong_tested_parents', lambda d, o: body(d, '/git/commits/' + 'c' * 40)['parents'].reverse())
    add('dependency_unmerged', lambda d, o: body(d, '/pulls/901').update(merged=False, merged_at=None))
    add('dependency_wrong_head', lambda d, o: body(d, '/pulls/901')['head'].update(sha='9' * 40))
    add('partial_threads', lambda d, o: body(d, readers.THREAD_QUERY).update(errors=[dict(message='synthetic partial')]))
    add('wrong_base', lambda d, o: body(d, '/git/ref/heads/main')['object'].update(sha='9' * 40))
    def independent_review_missing(d, o):
        body(d, '/pulls/1/reviews')[0]['user']['login'] = 'builder'
        exchange = advisory.fake.RawExchange(d['http'])
        github = readers.GitHubReads(exchange, readers.InjectedAuth('synthetic-no-credential'), 1000, 1001, 42)
        o['hold_coverage']['reviews'] = core.digest(github.reviews(1))
    add('review_by_author', independent_review_missing, 'blocked')
    def hold(d, o):
        p = d['board_projections'][0]
        placement = '00000000-0000-4000-8000-000000000004'
        p['history'].append(dict(update=dict(id=placement, if_rev=1,
            change=dict(kind='place', head=None, reason='sealed hold')), actor='fixture-owner', at_ms=100, revision=2))
        p.update(revision=2, holds=[placement])
        card = d['board'][0]['card']
        card.update(rev=2)
        card['pr_source']['history'] = copy.deepcopy(p['history'])
        o['hold_coverage']['card_revision'] = 2
    add('held', hold, 'blocked')
    return cases


class AdvisoryTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)

    def cli(self, fixture=FIXTURES, at=200, db=None, crash=None, success=0, output=None):
        command = [sys.executable, str(ROOT / '.github/scripts/integration_advisory.py'),
            '--sealed-fixture', str(fixture), '--db', str(db or self.root / 'ledger.db'), '--at', str(at)]
        if crash:
            command += ['--crash-at', crash]
        if output is not None:
            command += ['--output', str(output)]
        run = subprocess.run(command, capture_output=True, text=True)
        self.assertEqual(run.returncode, success, run.stderr)
        if success != 0:
            return run.stderr
        return json.loads(output.read_text() if output is not None else run.stdout)

    def files(self, directory):
        return {str(path.relative_to(directory)): (path.lstat().st_ino, path.lstat().st_mtime_ns,
                                                  os.readlink(path) if path.is_symlink() else None,
                                                  path.read_bytes() if path.is_file() else None)
                for path in directory.rglob('*')}

    def disposable_fixture(self, directory):
        bundle = advisory.sealed_fixture(FIXTURES)
        return write_bundle(directory, bundle['capture.json'], bundle['owner.json'])

    def test_verified_bytes_are_the_only_bytes_parsed(self):
        directory = self.disposable_fixture(self.root / 'fixture')
        expected = advisory.sealed_fixture(directory)
        read = advisory._read_fixture_bytes
        calls = []
        def replace_after_read(path, limit):
            data = read(path, limit)
            calls.append(path.name)
            if path.name == 'owner.json':
                path.write_text('{"unverified replacement":true}')
            return data
        with mock.patch.object(advisory, '_read_fixture_bytes', side_effect=replace_after_read):
            self.assertEqual(advisory.sealed_fixture(directory), expected)
        self.assertEqual(calls, ['seal.json', 'capture.json', 'owner.json'])
        with self.assertRaisesRegex(ValueError, 'sealed_fixture_digest'):
            advisory.sealed_fixture(directory)
        with self.assertRaisesRegex(ValueError, 'sealed_fixture_size_or_link'):
            advisory._read_fixture_bytes(directory / 'owner.json', 1)
        metadata = (directory / 'owner.json').stat()
        # A size check alone cannot bound a file that grows before the read.
        underreported = os.stat_result(tuple(metadata)[:6] + (0,) + tuple(metadata)[7:])
        with mock.patch.object(advisory.os, 'fstat', return_value=underreported):
            with self.assertRaisesRegex(ValueError, 'sealed_fixture_size_or_link'):
                advisory._read_fixture_bytes(directory / 'owner.json', 1)

    def test_cli_output_conflicts_refuse_without_any_writes(self):
        suffixes = ['', '.observer.json', '.observer.json.tmp', '.observer.lock', '-journal', '-wal', '-shm']
        targets = [('ledger', suffix) for suffix in suffixes] + [('input', name) for name in ['seal.json', 'capture.json', 'owner.json']]
        for populated in [False, True]:
            for kind, name in targets:
                for alias in ['direct', 'symlink', 'hardlink', 'parent_symlink']:
                    with self.subTest(populated=populated, kind=kind, name=name, alias=alias):
                        work = self.root / str(len(list(self.root.iterdir())))
                        fixture = self.disposable_fixture(work / 'fixture')
                        db = work / 'ledger.db'
                        if populated:
                            self.cli(fixture, db=db)
                        target = Path(str(db) + name) if kind == 'ledger' else fixture / name
                        output = target
                        if alias in {'symlink', 'hardlink'}:
                            output = work / 'report-alias'
                            if alias == 'hardlink':
                                if not target.exists():
                                    target.write_bytes(b'untouched sidecar sentinel')
                                os.link(target, output)
                            else:
                                output.symlink_to(target)
                        elif alias == 'parent_symlink':
                            parent = work / 'directory-alias'
                            parent.symlink_to(target.parent, target_is_directory=True)
                            output = parent / target.name
                        before = self.files(work)
                        error = self.cli(fixture, db=db, output=output, success=2)
                        self.assertIn('advisory_output_path_conflict', error)
                        self.assertEqual(before, self.files(work))

    def test_cli_ledger_input_aliases_refuse_without_any_writes(self):
        suffixes = ['', '.observer.json', '.observer.json.tmp', '.observer.lock', '-journal', '-wal', '-shm']
        for name in ['seal.json', 'capture.json', 'owner.json']:
            for suffix in suffixes:
                for alias in ['symlink', 'hardlink']:
                    with self.subTest(name=name, suffix=suffix, alias=alias):
                        work = self.root / str(len(list(self.root.iterdir())))
                        fixture = self.disposable_fixture(work / 'fixture')
                        db = work / 'ledger.db'
                        target = Path(str(db) + suffix)
                        if alias == 'symlink':
                            target.symlink_to(fixture / name)
                        else:
                            os.link(fixture / name, target)
                        before = self.files(work)
                        self.assertIn('sealed_input_ledger_path_conflict', self.cli(fixture, db=db, success=2))
                        self.assertEqual(before, self.files(work))
            with self.subTest(direct=name):
                work = self.root / ('direct-' + name)
                fixture = self.disposable_fixture(work / 'fixture')
                before = self.files(work)
                self.assertIn('sealed_input_ledger_path_conflict', self.cli(fixture, db=fixture / name, success=2))
                self.assertEqual(before, self.files(work))

    def test_cli_resolved_database_sidecars_and_normal_output_paths(self):
        fixture = self.disposable_fixture(self.root / 'fixture')
        db = self.root / 'real.db'
        expected = self.cli(fixture, db=db)
        linked_db = self.root / 'linked.db'
        linked_db.symlink_to(db)
        before = self.files(self.root)
        self.assertIn('advisory_output_path_conflict', self.cli(fixture, db=linked_db,
            output=Path(str(db) + '-journal'), success=2))
        self.assertEqual(before, self.files(self.root))
        for alias in ['direct', 'symlink', 'hardlink']:
            with self.subTest(alias=alias):
                target = fixture / ('ordinary-report-' + alias)
                target.write_text('replace this ordinary output')
                output = target
                if alias != 'direct':
                    output = self.root / ('report-' + alias)
                    if alias == 'symlink':
                        output.symlink_to(target)
                    else:
                        os.link(target, output)
                self.assertEqual(expected, self.cli(fixture, db=db, output=output))
                self.assertEqual(expected, json.loads(target.read_text()))

    def test_actual_cli_facts_and_existing_evaluator_reasons(self):
        bundle = advisory.sealed_fixture(FIXTURES)
        p1a = json.loads((ROOT / 'docs/integration-observe/p1a/source.json').read_text())
        self.assertEqual(bundle['capture.json']['board_projections'], [p1a['projection']])
        self.assertEqual(bundle['capture.json']['board'][0]['card'], p1a['card'])
        self.assertEqual(bundle['owner.json'], json.loads((ROOT / 'docs/integration-observe/p1b/snapshot.json').read_text()))
        archive = base64.b64decode(bundle['capture.json']['archives']['40001'])
        manifest, _, _ = advisory.checkout.archive_record(archive)
        self.assertEqual(manifest, json.loads((ROOT / 'docs/integration-observe/p2/producer.json').read_text()))
        for name, data, owner, action in variants():
            with self.subTest(name=name):
                fixture = write_bundle(self.root / name, data, owner)
                result = self.cli(fixture, db=self.root / (name + '.db'))
                row = result['rows'][0]
                self.assertEqual(row['next_action'], action, result)
                self.assertTrue(result['fixture_only'])
                self.assertEqual(row['facts']['identity'], row['identity'])
                self.assertEqual(row['queue_entry_attribution'], 'UNKNOWN')
                self.assertEqual(row['protected_group_attribution'], 'UNKNOWN')
                self.assertNotIn('would_enqueue', core.canonical(result))
                if name == 'complete':
                    self.assertEqual(row['identity']['head'], 'a' * 40)
                    self.assertEqual(row['identity']['base'], 'b' * 40)
                    self.assertEqual(row['facts']['dependencies'][0]['required_head'], 'f' * 40)
                    self.assertEqual(row['facts']['checks'][0]['attempt'], 1)
                    self.assertEqual(row['facts']['review']['actor'], 'reviewer')
                elif action == 'blocked':
                    self.assertTrue(row['reasons'])
                    self.assertFalse(row['source_gaps'])
                else:
                    self.assertTrue(row['source_gaps'])
                    self.assertEqual(row['owner_revocation'], 'UNKNOWN')

    def test_duplicate_restart_and_stale_re_evaluation(self):
        first = self.cli()
        self.assertEqual(first, self.cli())  # Separate process; exact duplicate.
        fresh = self.cli(db=self.root / 'fresh.db')
        self.assertEqual(first, fresh)  # Independent DB; byte-stable projection.
        expired = self.cli(at=300)['rows'][0]
        self.assertEqual(expired['next_action'], 'evidence missing/stale')
        self.assertIn('current_trusted_authorization', expired['reasons'])
        self.assertEqual(expired['snapshot_hash'], first['rows'][0]['snapshot_hash'])

    def test_before_commit_and_lost_ack_recovery(self):
        expected = self.cli(db=self.root / 'clean.db')
        for crash, code in [('before_commit', 71), ('after_commit', 72)]:
            with self.subTest(crash=crash):
                db = self.root / (crash + '.db')
                self.cli(db=db, crash=crash, success=code)
                self.assertEqual(expected, self.cli(db=db))
                self.assertEqual(expected, self.cli(db=db))

    def test_seal_tamper_duplicate_json_and_undeclared_input_fail_closed(self):
        data = advisory.sealed_fixture(FIXTURES)
        directory = write_bundle(self.root / 'fixture', data['capture.json'], data['owner.json'])
        path = directory / 'owner.json'
        path.write_text(path.read_text() + ' ')
        self.assertIn('sealed_fixture_digest', self.cli(directory, success=2))
        path.write_text('{"owner":1,"owner":2}')
        seal = json.loads((directory / 'seal.json').read_text())
        seal['sha256']['owner.json'] = hashlib.sha256(path.read_bytes()).hexdigest()
        (directory / 'seal.json').write_text(json.dumps(seal))
        self.assertIn('duplicate JSON key', self.cli(directory, success=2))
        seal['sha256']['plugin.py'] = '0' * 64
        (directory / 'seal.json').write_text(json.dumps(seal))
        self.assertIn('sealed_fixture_inventory', self.cli(directory, success=2))
        write_bundle(directory, data['capture.json'], data['owner.json'])
        path.unlink()
        os.mkfifo(path)
        self.assertIn('sealed_fixture_size_or_link', self.cli(directory, success=2))

    def test_changed_same_capture_conflicts_in_existing_ledger(self):
        self.cli()
        _, data, owner, _ = variants()[1]  # Draft differs at the same immutable capture id.
        directory = write_bundle(self.root / 'changed', data, owner)
        result = self.cli(directory)
        self.assertNotEqual(result['rows'][0]['next_action'], 'evidence supports human review')
        self.assertTrue(result['rows'][0]['integrity_holds'])

    def test_new_capture_revocation_replaces_prior_positive(self):
        first = self.cli()
        name, data, owner, _ = variants()[2]
        self.assertEqual(name, 'revoked')
        data['config']['capture_id'] = 'p4-revoked-after-grant'
        owner['sequence'] = 2
        directory = write_bundle(self.root / 'revoked', data, owner)
        revoked = self.cli(directory, at=201)
        self.assertEqual(revoked['rows'][0]['next_action'], 'evidence missing/stale')
        self.assertNotEqual(first['rows'][0]['snapshot_hash'], revoked['rows'][0]['snapshot_hash'])
        self.assertEqual(revoked['rows'][0]['owner_revocation'], 'UNKNOWN')


if __name__ == '__main__':
    unittest.main()
