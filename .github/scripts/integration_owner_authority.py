"""Private P1B binding to #2318 AuthorityBoundary; no installed caller or I/O.

The injected port must authenticate a current canonical Board lifecycle read,
including its durable floor. It is privileged application wiring, not a raw
receipt reader, JSON option, signature flag, integration or alternate store.
"""
from __future__ import annotations

from dataclasses import asdict
import json
from typing import Callable
import uuid

import integration_replay as core
from integration_readers import AuthorityBoundary, AuthorityRequest, Unavailable


class _CanonicalAuthority:
    """Validate the private lifecycle's current projection before issuance.

    The Rust model authenticates its journal and owner. This binding trusts only
    its injected authenticated current-read port. Historical signed receipts
    cannot be supplied in place of that port. Each snapshot/fence calls it anew.
    """

    def __init__(self, current: Callable[[AuthorityRequest], object], *, owner: str,
                 audience: str, policy_revision: int, epoch: str, repository_id: int,
                 clock: Callable[[], int]) -> None:
        self.current = current
        self.issuer_id = owner
        self.audience = audience
        self.policy_revision = policy_revision
        self.epoch = epoch
        self.repository_id = repository_id
        self.clock = clock
        self._token = object()
        self._sequence = 0
        self._clock_floor = 0
        self._seen: dict[str, tuple[int, str]] = {}

    def boundary(self) -> AuthorityBoundary:
        """Use the existing verifier capability; no second issuance mechanism."""
        return AuthorityBoundary(lambda request: self._token, self)

    def verify(self, envelope: object, request: AuthorityRequest,
               issue: Callable[[dict], object]) -> object:
        if envelope is not self._token:
            raise Unavailable('canonical_current_read_required')
        try:
            payload = json.loads(core.canonical(self.current(request)))
            self._check(payload, request)
        except Unavailable:
            raise
        except (KeyError, ValueError, TypeError, AttributeError, OSError):
            raise Unavailable('canonical_authority_invalid_or_unavailable') from None
        key = core.digest(dict(operation=request.operation, coverage=request.hold_coverage))
        digest = core.digest(payload)
        sequence = payload['sequence']
        if sequence < self._sequence:
            raise Unavailable('canonical_authority_rollback')
        prior = self._seen.get(key)
        if prior is not None and prior[0] == sequence and prior[1] != digest:
            raise Unavailable('canonical_authority_conflict')
        if key not in self._seen and len(self._seen) >= 128:
            raise Unavailable('canonical_authority_floor_capacity')
        self._sequence = sequence
        self._seen[key] = (sequence, digest)
        return issue(payload)

    def _check(self, p: dict, request: AuthorityRequest) -> None:
        if set(p) != {'source', 'owner', 'audience', 'policy_revision', 'epoch', 'repository_id',
                      'sequence', 'effective_version', 'revocations_complete', 'holds_complete',
                      'hold_coverage', 'holds', 'core_version', 'authorization', 'review_receipt',
                      'original_intent', 'base_advance'}:
            raise ValueError()
        identity = core.record(core.Identity, request.operation)
        if (not identity.valid() or identity.repo != request.repository or identity.pr != request.pr
                or identity.stage != request.stage or asdict(identity) != request.operation):
            raise ValueError()
        if (p['source'] != 'mill-owner-exact-op-v1' or p['owner'] != self.issuer_id
                or not self.issuer_id or not self.audience or p['audience'] != self.audience
                or not core.integer(self.policy_revision) or self.policy_revision == 0
                or not core.integer(p['policy_revision']) or p['policy_revision'] != self.policy_revision
                or str(uuid.UUID(p['epoch'])) != self.epoch or not uuid.UUID(self.epoch).int
                or not core.integer(self.repository_id) or self.repository_id == 0
                or not core.integer(p['repository_id']) or p['repository_id'] != self.repository_id
                or not core.integer(p['sequence']) or not core.integer(p['effective_version'])
                or not 0 < p['effective_version'] <= p['sequence'] < 128
                or p['revocations_complete'] is not True or p['holds_complete'] is not True
                or p['hold_coverage'] != request.hold_coverage or p['holds'] != []
                or type(p['core_version']) is not int or p['core_version'] != core.VERSION):
            raise ValueError()
        coverage = p['hold_coverage']
        if (set(coverage) != {'card_id', 'card_revision', 'timeline', 'reviews', 'threads'}
                or not uuid.UUID(coverage['card_id']).int or not core.integer(coverage['card_revision'])
                or any(not isinstance(coverage[k], str) or len(coverage[k]) != 64
                       or any(c not in '0123456789abcdef' for c in coverage[k])
                       for k in ['timeline', 'reviews', 'threads'])):
            raise ValueError()
        a = p['authorization']
        now = self.clock()
        if not core.integer(now) or now < self._clock_floor:
            raise Unavailable('canonical_authority_clock_rollback')
        self._clock_floor = now
        if (set(a) != {'issuer', 'approved', 'revoked', 'action', 'reference', 'issued_at', 'expires_at', 'operation'}
                or a['issuer'] != self.issuer_id or a['approved'] is not True or a['revoked'] is not False
                or a['operation'] != request.operation
                or a['action'] != ('enqueue' if request.stage == 'pre_enqueue' else 'finalize')
                or a['reference'] != f"mill-owner-exact-op-v1:{self.epoch}:{p['effective_version']}"
                or not all(core.integer(t) for t in [now, request.at, a['issued_at'], a['expires_at']])
                or not a['issued_at'] <= request.at <= now < a['expires_at']
                or now - request.at > 60 or a['expires_at'] - a['issued_at'] > 3600):
            raise ValueError()
        # Review and original-intent/base-advance evidence are owned by the
        # existing evaluator/ledger, never minted by this owner lifecycle.
        if any(p[k] is not None for k in ['review_receipt', 'original_intent', 'base_advance']):
            raise ValueError()
