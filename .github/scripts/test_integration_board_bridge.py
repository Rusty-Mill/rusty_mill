"""Offline authenticated-model handoff through the existing service entry."""
import copy
import json
from pathlib import Path
import sys
import tempfile
import unittest

import integration_observe as adapter
from integration_board_bridge import BoardProjectionBridge
import integration_readers as readers
import integration_replay as core
import integration_services as services
from test_integration_board_source import fixture
from test_integration_owner_authority import binding, SNAPSHOT
from test_integration_services import BASE, HEAD
import test_integration_services as service_tests


def data_fixture():
    data = fixture()
    data['board_projections'][0]['candidate']['base'] = BASE
    data['board_projections'][0]['history'][0]['update']['change']['candidate']['base'] = BASE
    data['board'][0]['card']['pr_source']['history'] = copy.deepcopy(data['board_projections'][0]['history'])
    data['config']['card_id'] = data['board'][0]['card']['id']
    return data


class ModelRead:
    def __init__(self, data):
        self.data = data
        self.calls = []

    def __call__(self, operation, arguments):
        self.calls.append((operation, copy.deepcopy(arguments)))
        if operation == 'card_get':
            return copy.deepcopy(self.data['board'][0])
        if operation == 'pr_source_model':
            assert arguments['update'] is None
            return copy.deepcopy(self.data['board_projections'][0])
        raise AssertionError('write or unknown read')


def observe(data, owner=None):
    port = ModelRead(data)
    github, _ = service_tests.ServiceTests().github(data)
    with tempfile.TemporaryDirectory() as directory:
        result = services.observe_services(core.record(adapter.Config, data['config']),
            Path(directory) / 'shadow.db', github, BoardProjectionBridge(port).reader(),
            clock=lambda: 200, authority=binding(lambda request: copy.deepcopy(owner or SNAPSHOT)).boundary(),
            opt_in=True, once=True)
    return result, port


def exercise_model(actual=None):
    data = data_fixture()
    if actual is not None:
        data['board'] = [dict(card=actual['card'])]
        data['board_projections'] = [actual['projection']]
        data['config']['card_id'] = actual['card']['id']
    result, port = observe(data)
    assert result['shadow']['current'][0]['would_admit'], result['gaps']
    assert all(op in {'card_get', 'pr_source_model'} for op, _ in port.calls)


class BoardBridgeTests(unittest.TestCase):
    def context(self):
        return dict(repository=readers.REPO, repository_id=1000, pr=1, pr_id=101, head=HEAD, base=BASE)

    def test_complete_bridge_through_service_entry(self):
        exercise_model()

    def test_missing_port_and_mutations_refused(self):
        with self.assertRaises(readers.Unavailable):
            BoardProjectionBridge().reader().card('card', self.context())
        port = ModelRead(data_fixture())
        with self.assertRaises(readers.Unavailable):
            BoardProjectionBridge(port).card_get('card_update', {})
        self.assertEqual(port.calls, [])

    def test_exact_holds_and_dependency_heads_cannot_be_overridden_by_owner(self):
        data = data_fixture()
        p = data['board_projections'][0]
        placement = '00000000-0000-4000-8000-000000000034'
        p['history'].append(dict(update=dict(id=placement, if_rev=1,
            change=dict(kind='place', head=HEAD, reason='synthetic hold')), actor='fixture-owner', at_ms=150, revision=2))
        p.update(revision=2, holds=[placement])
        card = data['board'][0]['card']
        card.update(rev=2)
        card['pr_source']['history'] = copy.deepcopy(p['history'])
        facts = BoardProjectionBridge(ModelRead(data)).reader().card(card['id'], self.context())
        self.assertEqual(facts['holds'], ['board-hold:' + placement])
        self.assertEqual(facts['dependencies'], [dict(pr=901, pr_id=1901, head='f' * 40)])
        owner = copy.deepcopy(SNAPSHOT)
        owner['hold_coverage']['card_revision'] = 2
        result, _ = observe(data, owner)
        self.assertFalse(result['shadow']['current'][0]['would_admit'])
        self.assertIn('hold_blocker_or_unknown', result['shadow']['current'][0]['reasons'])
        for field in ['head', 'pr_id']:
            with self.subTest(field=field):
                data = data_fixture()
                p = data['board_projections'][0]
                dep = p['dependencies'][0]
                if field == 'head': dep['head'] = '9' * 40
                else: dep['pull']['pr_id'] = 1902
                p['history'][0]['update']['change']['dependencies'] = copy.deepcopy(p['dependencies'])
                data['board'][0]['card']['pr_source']['history'] = copy.deepcopy(p['history'])
                result, _ = observe(data)
                self.assertFalse(result['shadow']['current'][0]['would_admit'])

    def test_exact_candidate_revision_complete_history_and_closing_fence(self):
        for case in ['pr', 'pr_id', 'head', 'base', 'unscoped-base', 'revision', 'history', 'complete', 'closing']:
            with self.subTest(case=case):
                data = data_fixture()
                p = data['board_projections'][0]
                if case in {'pr', 'pr_id'}: p['candidate']['pull'][case] += 1
                if case in {'head', 'base'}: p['candidate'][case] = '9' * 40
                if case == 'unscoped-base': p['candidate']['base'] = None
                if case == 'revision': p['revision'] += 1
                if case == 'history': p['history'] = []
                if case == 'complete': p['complete'] = False
                port = ModelRead(data)
                def read(operation, arguments):
                    result = port(operation, arguments)
                    if case == 'closing' and operation == 'card_get' and len(port.calls) > 1:
                        result['card']['rev'] += 1
                    return result
                with self.assertRaises(readers.Unavailable):
                    BoardProjectionBridge(read).reader().card(data['config']['card_id'], self.context())


if __name__ == '__main__':
    if sys.argv[1:] == ['--model-bridge']:
        exercise_model(json.load(sys.stdin))
    else:
        unittest.main()
