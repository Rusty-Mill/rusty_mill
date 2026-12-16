"""Offline P1B model/boundary/evaluator/ledger checks. No service activation."""
import copy
from dataclasses import asdict
import json
from pathlib import Path
import sys
import tempfile
import unittest

import integration_observe as adapter
import integration_readers as readers
import integration_replay as core
import integration_service_fixture as raw
import integration_services as services
from integration_owner_authority import _CanonicalAuthority
from test_integration_board_source import fixture
from test_integration_services import ROOT
import test_integration_services as service_tests

SNAPSHOT = json.loads((ROOT / 'docs/integration-observe/p1b/snapshot.json').read_text())


def binding(current, clock=lambda: 200):
    return _CanonicalAuthority(current, owner='owner', audience='integration-observe', policy_revision=1,
                               epoch=SNAPSHOT['epoch'], repository_id=1000, clock=clock)


def request(at=200):
    return readers.AuthorityRequest(readers.REPO, 1, 'pre_enqueue',
        copy.deepcopy(SNAPSHOT['authorization']['operation']), at, copy.deepcopy(SNAPSHOT['hold_coverage']))


def service(db, current, at=200, crash=None):
    data = fixture()
    data['config']['card_id'] = data['board_projections'][0]['card_id']
    config = core.record(adapter.Config, data['config'])
    github, _ = service_tests.ServiceTests().github(data)
    board = readers.MillBoardReads(raw.RawBoard(data['board']), projection=lambda args: data['board_projections'][0])
    return services.observe_services(config, db, github, board, clock=lambda: at,
        authority=binding(current, clock=lambda: at).boundary(), opt_in=True, once=True, crash=crash)


class CanonicalAuthorityTests(unittest.TestCase):
    def test_model_fixture_reaches_existing_adapter_evaluator_and_ledger(self):
        with tempfile.TemporaryDirectory() as directory:
            db = Path(directory) / 'shadow.db'
            result = service(db, lambda r: copy.deepcopy(SNAPSHOT))
            self.assertTrue(result['shadow']['current'][0]['would_admit'], result)
            again = service(db, lambda r: copy.deepcopy(SNAPSHOT), at=201)
            self.assertTrue(again['shadow']['current'][0]['would_admit'], again)
            self.assertEqual(result['shadow']['current'][0]['intent_key'], again['shadow']['current'][0]['intent_key'])
            expired = service(db, lambda r: copy.deepcopy(SNAPSHOT), at=300)
            self.assertFalse(expired['shadow']['current'][0]['would_admit'], expired)

    def test_raw_assertions_cannot_bypass_authenticated_current_port(self):
        b = binding(lambda r: copy.deepcopy(SNAPSHOT))
        with self.assertRaisesRegex(readers.Unavailable, 'current_read_required'):
            readers.AuthorityBoundary(lambda r: SNAPSHOT, b).snapshot(request())
        with self.assertRaisesRegex(readers.Unavailable, 'interface_unavailable'):
            readers.AuthorityBoundary().snapshot(request())
        # Neither the normal raw fixture CLI nor its JSON can install this binding.
        with tempfile.TemporaryDirectory() as directory:
            data = fixture(); data['owner_authority'] = copy.deepcopy(SNAPSHOT)
            path = Path(directory) / 'fixture.json'; path.write_text(json.dumps(data))
            result = raw.once(path, Path(directory) / 'shadow.db', 200)
            self.assertFalse(result['shadow']['current'][0]['would_admit'])
            self.assertTrue(any('private_authenticated' in gap for gap in result['gaps']))

    def test_missing_expired_revoked_conflicting_or_partial_records_deny(self):
        edits = [lambda p: p.update(owner='generic-admin'), lambda p: p.update(audience='other'),
                 lambda p: p.update(policy_revision=2), lambda p: p.update(epoch='00000000-0000-0000-0000-000000000099'),
                 lambda p: p.update(repository_id=999), lambda p: p.update(sequence=0),
                 lambda p: p.update(sequence=True), lambda p: p.update(sequence=128),
                 lambda p: p.update(effective_version=2), lambda p: p.update(revocations_complete=False),
                 lambda p: p.update(holds_complete=False), lambda p: p.update(hold_coverage={}),
                 lambda p: p.update(core_version=core.VERSION+1), lambda p: p.update(source='wheelhouse-ui'),
                 lambda p: p['authorization'].update(issuer='agent'), lambda p: p['authorization'].update(approved=False),
                 lambda p: p['authorization'].update(approved=1), lambda p: p['authorization'].update(action='finalize'),
                 lambda p: p['authorization'].update(revoked=True),
                 lambda p: p['authorization'].update(expires_at=200), lambda p: p['authorization'].update(issued_at=201),
                 lambda p: p['authorization'].update(reference='old-receipt'),
                 lambda p: p['authorization']['operation'].update(head='c'*40),
                 lambda p: p['authorization']['operation'].update(base='c'*40),
                 lambda p: p.update(review_receipt={'approved': True}), lambda p: p.update(extra='unknown'),
                 lambda p: p.pop('effective_version')]
        for edit in edits:
            with self.subTest(edit=edit):
                payload = copy.deepcopy(SNAPSHOT); edit(payload)
                with self.assertRaises(readers.Unavailable): binding(lambda r: payload).boundary().snapshot(request())
        for payload in [None, {}, {'verified': True}, 'signed-but-historical-receipt']:
            with self.subTest(payload=payload), self.assertRaises(readers.Unavailable):
                binding(lambda r: payload).boundary().snapshot(request())
        def revoked(r): raise readers.Unavailable('authority_revoked')
        with self.assertRaisesRegex(readers.Unavailable, 'authority_revoked'):
            binding(revoked).boundary().snapshot(request())

    def test_request_identity_stage_head_base_and_freshness_are_bound(self):
        for edit in [lambda r: r.update(repository='other/repo'), lambda r: r.update(pr=2),
                     lambda r: r.update(stage='queued_finality'), lambda r: r.update(at=201),
                     lambda r: r.update(at=139), lambda r: r['operation'].update(head='c'*40),
                     lambda r: r['operation'].update(base='c'*40), lambda r: r.update(hold_coverage={})]:
            value = asdict(request()); edit(value)
            with self.subTest(edit=edit), self.assertRaises(readers.Unavailable):
                binding(lambda r: SNAPSHOT).boundary().snapshot(readers.AuthorityRequest(**value))

    def test_current_read_repeats_and_detects_sequence_and_same_revision_conflicts(self):
        payload = copy.deepcopy(SNAPSHOT); calls = []
        def current(r): calls.append(r); return payload
        boundary = binding(current).boundary()
        first = boundary.snapshot(request()); first['authorization']['approved'] = False
        self.assertTrue(boundary.snapshot(request())['authorization']['approved'])
        self.assertEqual(len(calls), 2)
        payload['sequence'] = 3
        self.assertEqual(boundary.snapshot(request())['sequence'], 3)
        payload['sequence'] = 1
        with self.assertRaisesRegex(readers.Unavailable, 'rollback'): boundary.snapshot(request())
        payload['sequence'] = 3; payload['authorization']['expires_at'] += 1
        with self.assertRaisesRegex(readers.Unavailable, 'conflict'): boundary.snapshot(request())

    def test_clock_rollback_cannot_revive_an_expired_receipt(self):
        now = [200]
        boundary = binding(lambda r: SNAPSHOT, clock=lambda: now[0]).boundary()
        boundary.snapshot(request())
        now[0] = 300
        with self.assertRaises(readers.Unavailable): boundary.snapshot(request(300))
        now[0] = 200
        with self.assertRaisesRegex(readers.Unavailable, 'clock_rollback'): boundary.snapshot(request())

    def test_version_change_and_revocation_between_capture_and_fence_block_existing_ledger(self):
        for revoked in [False, True]:
            calls = []
            def current(r):
                calls.append(r)
                if len(calls) > 1 and revoked: raise readers.Unavailable('authority_revoked')
                payload = copy.deepcopy(SNAPSHOT)
                if len(calls) > 1: payload['sequence'] = 3
                return payload
            with tempfile.TemporaryDirectory() as directory:
                result = service(Path(directory) / 'shadow.db', current)
                self.assertGreaterEqual(len(calls), 2)
                self.assertFalse(result['shadow']['current'][0]['would_admit'], result)
                self.assertTrue(result['gaps'])

    def test_finality_current_authorization_does_not_invent_original_intent_or_advance(self):
        # Exact finality grants exist in the Rust lifecycle. The existing ledger
        # still owns original intent and any separate newer-base authorization.
        p = copy.deepcopy(SNAPSHOT)
        op = p['authorization']['operation']; op.update(stage='queued_finality', group='1'*40,
            group_base=op['base'], parents=[op['base'], op['head']])
        p['authorization']['action'] = 'finalize'
        r = readers.AuthorityRequest(readers.REPO, 1, 'queued_finality', op, 200, p['hold_coverage'])
        result = binding(lambda r: p).boundary().snapshot(r)
        self.assertIsNone(result['original_intent']); self.assertIsNone(result['base_advance'])
        p['base_advance'] = {'approved': True}
        with self.assertRaises(readers.Unavailable): binding(lambda r: p).boundary().snapshot(r)


if __name__ == '__main__':
    if sys.argv[1:] == ['--model-projection']:
        # Rust supplies its actual authenticated model result on stdin. This
        # test-only bridge cannot choose clients, keys or production exchanges.
        payload = json.load(sys.stdin)
        assert payload == SNAPSHOT
        with tempfile.TemporaryDirectory() as directory:
            result = service(Path(directory) / 'shadow.db', lambda r: payload)
            assert result['shadow']['current'][0]['would_admit'], result
    else:
        unittest.main()
