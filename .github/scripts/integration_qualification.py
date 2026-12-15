"""Default-off qualification invocation; privileged Python wiring, no live CLI.

The caller supplies already authenticated, read-only Board/current-owner ports
and an independently retained owner floor. No transport, credential discovery,
authority initialization, scheduler, queue client or operator publication exists.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass, field
import os
from pathlib import Path
import stat
from typing import Callable
import uuid

import integration_advisory as advisory
import integration_checkout as checkout
import integration_observe as adapter
from integration_owner_authority import _CanonicalAuthority
import integration_readers as readers
import integration_replay as core
import integration_services as services


@dataclass(frozen=True)
class Profile:
    """Application-owned exact operation and trust pins; never parsed from fixtures."""
    pr: int
    pr_id: int
    card_id: str
    head: str
    base: str
    reviewers: tuple[str, ...]
    owner: str
    audience: str
    policy_revision: int
    epoch: str

    def validate(self) -> None:
        if (not all(type(n) is int and n > 0 for n in [self.pr, self.pr_id, self.policy_revision])
                or str(uuid.UUID(self.card_id)) != self.card_id or not uuid.UUID(self.card_id).int
                or str(uuid.UUID(self.epoch)) != self.epoch or not uuid.UUID(self.epoch).int
                or not core.SHA.fullmatch(self.head) or not core.SHA.fullmatch(self.base)
                or self.head == self.base or not self.reviewers
                or any(not isinstance(s, str) or not s.strip() for s in
                       (*self.reviewers, self.owner, self.audience))):
            raise ValueError('qualification_trusted_profile')


@dataclass(frozen=True)
class ReadPorts:
    """Privileged application setup, not self-authentication by untrusted inputs.

    card/projection must use the same authenticated read-only Board identity.
    current must perform the authenticated canonical P1B read and durably retain
    its independent signature/sequence/time floor before returning. Missing
    implementations stay unavailable: this does not install transport auth.
    archives is the existing bounded connector/materializer, producer the
    independent P2 verifier. These never receive queue or mutation credentials.
    """
    exchange: readers.Exchange = field(repr=False)
    auth: readers.InjectedAuth = field(repr=False)
    card: readers.CardGet = field(repr=False)
    projection: Callable[[dict], dict] = field(repr=False)
    current: Callable[[readers.AuthorityRequest], object] = field(repr=False)
    archives: readers.ArtifactArchives | None = field(default=None, repr=False)
    producer: checkout.ProducerBoundary | None = field(default=None, repr=False)


class _PinnedGitHub(readers.GitHubReads):
    def __init__(self, profile: Profile, ports: ReadPorts) -> None:
        super().__init__(ports.exchange, ports.auth, 1347460591, 15368, 343040942,
                         archives=ports.archives, producer=ports.producer)
        self.profile = profile

    def pull(self, number: int) -> dict:
        result = super().pull(number)
        p = self.profile
        # Dependency pulls use this same existing reader; their exact identities
        # are independently bound to P1A's complete dependency declarations.
        if number == p.pr and (self.pull_cache[number].get('id') != p.pr_id
                or result['head'] != p.head or result['base'] != p.base):
            raise readers.Unavailable('qualification_exact_candidate_changed')
        return result


def _private_store(db: Path) -> None:
    """Require a caller-provisioned isolated POSIX directory; never repair ACLs."""
    if os.name != 'posix' or db.absolute() != db.resolve():
        raise ValueError('qualification_private_posix_store_required')
    parent = db.parent.stat()
    if (not stat.S_ISDIR(parent.st_mode) or parent.st_uid != os.geteuid()
            or stat.S_IMODE(parent.st_mode) & 0o077):
        raise ValueError('qualification_private_directory_required')
    for suffix in ['', '-journal', '-wal', '-shm', '.observer.lock', '.observer.json', '.observer.json.tmp']:
        path = Path(str(db) + suffix)
        if not path.exists() and not path.is_symlink():
            continue
        item = path.lstat()
        if (not stat.S_ISREG(item.st_mode) or item.st_uid != os.geteuid()
                or item.st_nlink != 1 or stat.S_IMODE(item.st_mode) & 0o077):
            raise ValueError('qualification_private_store_required')
    # The existing lock opener preserves this mode. Never set a process-wide umask.
    fd = os.open(str(db) + '.observer.lock', os.O_CREAT | os.O_NOFOLLOW | os.O_WRONLY, 0o600)
    os.close(fd)


def invoke(profile: Profile, db: Path, capture_id: str, *, ports: ReadPorts | None = None,
           clock: Callable[[], int], enabled: bool = False, opt_in: bool = False,
           once: bool = False, crash: str | None = None) -> dict:
    """Capture one private advisory using the existing evaluator and ledger.

    Enabling this source hook is separate from authorization to invoke live reads.
    Disabled calls do no I/O. There is no output path, remote writer, queue/UI port
    or fallback auth; the return value stays with the trusted private caller.
    """
    if enabled is not True:
        return dict(activation='disabled', advisory_only=True, rows=[])
    if opt_in is not True or once is not True:
        raise ValueError('explicit_one_shot_opt_in_required')
    profile.validate()
    if ports is None:
        raise ValueError('qualification_authenticated_read_ports_unavailable')
    if not isinstance(capture_id, str) or not capture_id or len(capture_id) > 128:
        raise ValueError('qualification_capture_identity')
    config = adapter.Config(readers.REPO, 1347460591, 'main', profile.pr, 'pre_enqueue',
        profile.card_id, 15368, 343040942, capture_id, list(profile.reviewers), [profile.owner])
    config.validate()
    at = clock()
    if not core.integer(at):
        raise ValueError('explicit_time_required')
    db = db.absolute()
    _private_store(db)
    github = _PinnedGitHub(profile, ports)
    board = readers.MillBoardReads(ports.card, projection=ports.projection)
    authority = _CanonicalAuthority(ports.current, owner=profile.owner, audience=profile.audience,
        policy_revision=profile.policy_revision, epoch=profile.epoch,
        repository_id=1347460591, clock=clock).boundary()
    fingerprint = core.digest(dict(mode='qualification-advisory-v1', config=asdict(config), profile=asdict(profile)))
    result = adapter._commit_once(config, db, at, fingerprint,
        lambda revision, state: services.ServiceObservationSource(config,
            services.ServiceTransport(config, github, board, authority, clock), at, revision, state), False, crash)
    report = advisory.compose(result, db, core.Policy(config.repository, config.reviewers, config.authorizers, False))
    # The shared journal may first finish an earlier interrupted delivery. Never
    # return that receipt as this request's exact-operation qualification.
    if result['processed_capture'] != capture_id:
        raise ValueError('qualification_prior_pending_delivery_recovered_retry_required')
    for row in report['rows']:
        identity = row['identity']
        if row['next_action'] == 'evidence supports human review' and (
                identity['head'] != profile.head or identity['base'] != profile.base
                or identity['pr'] != profile.pr or identity['stage'] != 'pre_enqueue'):
            raise ValueError('qualification_receipt_exact_operation_mismatch')
    report.update(fixture_only=False, activation='private_one_shot', limits=[
        'Private read-only advisory; no automated queue eligibility or operator publication.',
        'Transport authentication and durable owner floor require separately approved installed ports.',
        'Native queue-entry and protected-group attribution remain UNKNOWN; P3 is blocked.'])
    return report
