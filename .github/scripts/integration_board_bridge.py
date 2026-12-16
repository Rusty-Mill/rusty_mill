"""Uninstalled P1A read bridge; no credential lookup, route or write operation.

The injected application port must bind both existing library reads to the same
transport-authenticated read-only identity. JSON cannot install that port.
"""
from __future__ import annotations

import copy
from typing import Callable

import integration_readers as readers
import integration_replay as core


class BoardProjectionBridge:
    """Bridge card_get and unregistered pr_source_model through existing checks.

    A caller without an authenticated library read port leaves this unavailable.
    This does not register either operation on a transport or provision identity.
    """
    def __init__(self, read: Callable[[str, dict], dict] | None = None) -> None:
        self._read = read
        self._card: dict | None = None

    def card_get(self, operation: str, arguments: dict) -> dict:
        if (operation != 'card_get' or set(arguments) != {'id', 'history'}
                or arguments['history'] != 'all'):
            raise readers.Unavailable('board_bridge_read_only')
        if self._read is None:
            raise readers.Unavailable('board_bridge_authenticated_port_unavailable')
        raw = self._read('card_get', dict(arguments))
        self._card = copy.deepcopy(raw)
        return raw

    def projection(self, arguments: dict) -> dict:
        if self._read is None or self._card is None:
            raise readers.Unavailable('board_bridge_authenticated_port_unavailable')
        try:
            card = self._card['card']
            context = arguments['context']
            if (set(arguments) != {'id', 'revision', 'context'}
                    or arguments['id'] != card['id'] or arguments['revision'] != card['rev']
                    or not core.integer(arguments['revision'])
                    or context['repository'] != readers.REPO
                    or not all(core.SHA.fullmatch(context[k]) for k in ['head', 'base'])):
                raise ValueError()
            candidate = dict(pull={k: context[k] for k in ['repository', 'repository_id', 'pr', 'pr_id']},
                             head=context['head'], target='main', base=context['base'])
            # The operation is a library read with no gesture/update capability.
            result = self._read('pr_source_model', dict(id=card['id'], revision=card['rev'],
                                                       candidate=candidate, update=None))
            if result['candidate'] != candidate:
                raise ValueError()
            closing = self._read('card_get', dict(id=card['id'], history='all'))
            if closing['card'] != card or closing.get('comments_omitted'):
                raise readers.Unavailable('board_bridge_closing_revision_or_content_changed')
            readers.board_projection(result, card, context)
            return result
        except readers.Unavailable:
            raise
        except (KeyError, TypeError, ValueError, AttributeError):
            raise readers.Unavailable('board_bridge_exact_projection_unavailable') from None

    def reader(self) -> readers.MillBoardReads:
        """Reuse the normal read adapter, including its later capture fence."""
        return readers.MillBoardReads(self.card_get, projection=self.projection)
