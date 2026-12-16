"""Opt-in one-shot adapter. Default CLI remains fixture-only.

The injected service backend lives in integration_services; no activation or
credential discovery is installed. Unsupported joins remain ineligible.
"""
from __future__ import annotations

import argparse
from contextlib import contextmanager
from dataclasses import asdict, dataclass
import fcntl
import json
import os
from pathlib import Path
import sqlite3
from typing import Any, Callable, Iterator, Protocol

from ci_plan import TESTED_RECORD_FILE

import integration_replay as core
import integration_shadow as shadow

VERSION = 2
MAX_READS = 80
# Bounded retained tickets; no eviction or deduplication/floor loss.
MAX_CAPTURES = 512
MAX_PAGES = 10
PAGE_SIZE = 100
MAX_BYTES = 1024 * 1024
MAX_SPAN = 30
MAX_AGE = 60
CI_AGE = 3600
REVIEW_AGE = 3600
OWNER_AGE = 3600
# Reserved .invalid hosts deliberately prevent inventing production Board/owner URLs.
HOSTS = {'github':'api.github.com','board':'mill-board.fixture.invalid',
         'owner':'owner-receipts.fixture.invalid'}
READS = frozenset({'github.repository','github.pull','github.main','github.timeline',
                  'github.reviews','github.threads','github.queue','github.ci',
                  'github.commit','github.dependency','github.ancestry','board.card',
                  'owner.verified_receipts','owner.fence'})


class Gap(ValueError):
    """A source cannot prove coverage/provenance. Never an implicit all-clear."""
    def __init__(self, code: str, retry_after: int = 0) -> None:
        super().__init__(code)
        self.code, self.retry_after = code, retry_after


@dataclass(frozen=True)
class Read:
    operation: str
    host: str
    repository: str
    subject: str
    page: int


class ReadTransport(Protocol):
    fixture_only: bool
    def read(self, request: Read) -> dict[str, Any]: ...


class FakeTransport:
    """Strict ordered synthetic replies; cannot acquire credentials or use a socket."""
    fixture_only = True

    def __init__(self, replies: list[dict[str, Any]]) -> None:
        self.replies = iter(replies)
        self.calls: list[Read] = []

    def read(self, request: Read) -> dict[str, Any]:
        self.calls.append(request)
        try:
            entry = next(self.replies)
        except StopIteration as exc:
            raise Gap('missing_fake_read:'+request.operation) from exc
        if entry['request'] != asdict(request):
            raise Gap('unexpected_read:'+request.operation)
        return entry['response']


@dataclass(frozen=True)
class Config:
    repository: str
    repository_id: int
    base_ref: str
    pr: int
    stage: str
    card_id: str
    app_id: int
    workflow_id: int
    capture_id: str
    reviewers: list[str]
    authorizers: list[str]

    def validate(self) -> None:
        if (self.repository != shadow.REPO or self.base_ref != 'main'
                or self.stage not in {'pre_enqueue','queued_finality'}
                or not all(core.integer(n) and n > 0 for n in
                           [self.repository_id,self.pr,self.app_id,self.workflow_id])
                or not all(isinstance(s,str) and s for s in [self.card_id,self.capture_id])
                or not isinstance(self.reviewers,list) or not isinstance(self.authorizers,list)
                or not self.reviewers or not self.authorizers
                or not all(isinstance(a,str) and a for a in self.reviewers+self.authorizers)):

            raise Gap('unsupported_scope')

    @property
    def policy(self) -> core.Policy:
        return core.Policy(self.repository,self.reviewers,self.authorizers,True)


class Reads:
    """Bounded, pinned named reads. Zero automatic retries and no redirect following."""
    def __init__(self, transport: ReadTransport, config: Config, at: int) -> None:
        if transport.fixture_only is not True:
            from integration_services import ServiceTransport
            if not isinstance(transport,ServiceTransport):
                raise Gap('unconfigured_production_transport')
        config.validate()
        self.transport,self.config,self.at = transport,config,at
        self.receipts: list[dict[str, Any]] = []
        self.times: list[int] = []

    def page(self, operation: str, subject: str, page: int = 1) -> dict[str, Any]:
        if operation not in READS or not 1 <= page <= MAX_PAGES:
            raise Gap('unsupported_read_or_write')
        if len(self.receipts) >= MAX_READS:
            raise Gap('read_budget')
        allowed_subject = (subject == shadow.REPO if operation=='github.repository' else
                           subject == 'main' if operation=='github.main' else
                           isinstance(subject,str) and bool(core.SHA.fullmatch(subject)) if operation=='github.commit' else
                           subject.isdigit() and int(subject)>0 if operation=='github.dependency' else
                           len(subject.split(':'))==2 and all(core.SHA.fullmatch(s) for s in subject.split(':')) if operation=='github.ancestry' else
                           subject == self.config.card_id if operation=='board.card' else subject == str(self.config.pr))
        if not allowed_subject:
            raise Gap('unsupported_read_subject')
        request = Read(operation,HOSTS[operation.split('.')[0]],shadow.REPO,subject,page)
        reply = self.transport.read(request)
        if not isinstance(reply,dict) or not core.integer(reply.get('status')):
            raise Gap('invalid_read_reply')
        self.receipts.append(dict(request=asdict(request),hash=core.digest(reply),observed_at=reply.get('observed_at')))
        if reply.get('errors') or reply.get('truncated') is True:
            raise Gap('partial_or_graphql_error')
        # No response-provided URL is ever followed, including same-host redirects.
        if reply['host'] != request.host or reply['status'] in {301,302,303,307,308}:
            raise Gap('redirect_or_foreign_host')
        status = reply['status']
        if status in {429,503}:
            delay = reply.get('retry_after')
            if not core.integer(delay) or not 1 <= delay <= 60:
                raise Gap('unbounded_retry_after')
            raise Gap('read_backoff:'+operation,delay)
        if status != 200:
            raise Gap('unsupported_read:'+operation)
        if len(core.canonical(reply).encode()) > MAX_BYTES:
            raise Gap('response_size')
        if (reply['repository'] != shadow.REPO or not core.integer(reply['repository_id'])
                or reply['repository_id'] != self.config.repository_id
                or reply['capture_id'] != self.config.capture_id):
            raise Gap('foreign_repository_or_capture')
        when = reply['observed_at']
        if not core.integer(when) or not self.at-MAX_SPAN <= when <= self.at:
            raise Gap('mixed_or_stale_capture_time')
        self.times.append(when)
        return reply

    def one(self, operation: str, subject: str) -> dict[str, Any]:
        reply = self.page(operation,subject)
        if reply['complete'] is not True or reply['next_page'] is not None:
            raise Gap('incomplete_single_read:'+operation)
        if not isinstance(reply['record'],dict):
            raise Gap('missing_record:'+operation)
        return reply['record']

    def all(self, operation: str, subject: str) -> list[dict[str, Any]]:
        rows: dict[str, dict] = {}
        for page in range(1,MAX_PAGES+1):
            reply = self.page(operation,subject,page)
            items = reply['items']
            if not isinstance(items,list) or len(items) > PAGE_SIZE:
                raise Gap('invalid_page:'+operation)
            for row in items:
                identity = row['id']
                if not ((isinstance(identity,str) and identity.strip()) or (core.integer(identity) and identity>0)):
                    raise Gap('unknown_record_identity:'+operation)
                key = str(identity)
                if key in rows and rows[key] != row:
                    raise Gap('conflicting_overlap:'+operation)
                rows[key] = row
            if reply['next_page'] is None:
                if reply['complete'] is not True:
                    raise Gap('incomplete_pages:'+operation)
                return [rows[k] for k in sorted(rows)]
            if reply['complete'] is not False or reply['next_page'] != page+1:
                raise Gap('invalid_page_cursor:'+operation)
        raise Gap('page_budget:'+operation)


@dataclass(frozen=True)
class GitHubReadPort:
    reads: Reads
    pr: int

    def one(self, name: str, subject: str | None = None) -> dict[str, Any]:
        return self.reads.one('github.'+name,str(self.pr) if subject is None else subject)

    def collection(self, name: str) -> list[dict[str, Any]]:
        return self.reads.all('github.'+name,str(self.pr))


@dataclass(frozen=True)
class BoardReadPort:
    reads: Reads
    card_id: str

    def card(self) -> dict[str, Any]:
        return self.reads.one('board.card',self.card_id)


@dataclass(frozen=True)
class VerifiedOwnerReadPort:
    """Fixture stand-in for a private verifier, not a signature implementation."""
    reads: Reads
    pr: int

    def receipts(self) -> dict[str, Any]:
        record = self.reads.one('owner.verified_receipts',str(self.pr))
        if self.reads.transport.fixture_only is not True:
            if not self.reads.transport.verified_owner_payload(record):
                raise Gap('unverified_production_owner')
            return record
        if record['revocations_complete'] is not True:
            raise Gap('incomplete_owner_revocation_coverage')
        proof = record['fixture_verified_hash']
        if proof != core.digest({k:v for k,v in record.items() if k != 'fixture_verified_hash'}):
            raise Gap('unverified_owner_receipt')
        return record

    def fence(self) -> dict[str, Any]:
        return self.reads.one('owner.fence',str(self.pr))


def evidence(identity: core.Identity, source: str, observed: int, expires: int,
             scope: dict | None = None, origin: str = 'synthetic') -> core.Evidence:
    return core.Evidence(origin,source,observed,expires,asdict(identity) if scope is None else scope)


def stamp(record: dict, identity: core.Identity, at: int, origin: str = 'synthetic') -> core.Attestation:
    """Map an already verified receipt without repairing its issuer/scope/expiry."""
    if not isinstance(record['reference'],str) or not record['reference'].strip():
        raise Gap('missing_receipt_reference')
    if type(record['revoked']) is not bool or type(record['approved']) is not bool:
        raise Gap('unknown_owner_state')
    return core.Attestation(record['issuer'],False if record['revoked'] is True else record['approved'],
                            evidence(identity,'owner:'+record['reference'],record['issued_at'],
                                     min(record['expires_at'],record['issued_at']+OWNER_AGE),record['operation'],origin))


class ObservationAdapter:
    """ObservationSource implementation: join one bounded capture, never evaluate."""
    def __init__(self, config: Config, transport: ReadTransport, at: int,
                 revision: int, previous: dict[str, Any]) -> None:
        self.config,self.at,self.revision,self.previous = config,at,revision,previous
        self.reads = Reads(transport,config,at)
        self.policy = core.Policy(config.repository,config.reviewers,config.authorizers,transport.fixture_only is True)
        self.public_origin = 'synthetic' if transport.fixture_only else 'public'
        self.owner_origin = 'synthetic' if transport.fixture_only else 'owner_supplied'
        self.github = GitHubReadPort(self.reads,config.pr)
        self.board = BoardReadPort(self.reads,config.card_id)
        self.owner = VerifiedOwnerReadPort(self.reads,config.pr)
        self.gaps: list[str] = []
        self.retry_after = 0
        self.fences: dict[str, Any] = {}
        self.identity = core.Identity(config.stage,shadow.REPO,config.pr,None,None,'','',[])

    def evidence(self, identity: core.Identity, source: str, observed: int, expires: int,
                 scope: dict | None = None, origin: str | None = None) -> core.Evidence:
        return evidence(identity,source,observed,expires,scope,self.public_origin if origin is None else origin)

    def _fence(self, name: str, version: int, record: dict) -> None:
        """Ingress provenance floor, not an eligibility or quarantine engine."""
        if not core.integer(version) or version < 1:
            raise Gap('unknown_authority_revision:'+name)
        if version < self.previous.get(name+'_floor',0) or version < self.previous.get(name+'_revision',0):
            raise Gap('late_authority_revision:'+name)
        digest = core.digest(record)
        if version == self.previous.get(name+'_revision') and digest != self.previous.get(name+'_hash'):
            self.fences[name+'_floor'] = version+1
            raise Gap('conflicting_authority_revision:'+name)
        self.fences.update({name+'_revision':version,name+'_hash':digest})

    def _check_ci(self, row: dict, identity: core.Identity) -> core.Check:
        """Join pinned run/attempt, executed gate and immutable tested commit facts."""
        c = self.config
        expected_head = identity.head if row['event']=='pull_request' else identity.group
        expected_base = identity.base if row['event']=='pull_request' else identity.group_base
        if (not all(core.integer(row[k]) and row[k]>0 for k in ['repository_id','workflow_id','app_id','run_id'])
                or row['repository_id'] != c.repository_id or row['repository'] != shadow.REPO
                or row['workflow_id'] != c.workflow_id or row['workflow'] != '.github/workflows/ci.yml'
                or row['app_id'] != c.app_id or row['app'] != 'github-actions'
                or row['head'] != expected_head or row['base'] != expected_base
                or not core.integer(row['attempt']) or row['attempt'] < 1
                or row['required_binding_complete'] is not True or row['jobs_complete'] is not True):
            raise Gap('ci_identity_or_coverage')
        run,attempt = row['run_id'],row['attempt']
        tree = row['tested_tree']
        commit = self.github.one('commit',row['tested_commit'])
        if (tree['run_id'] != run or tree['attempt'] != attempt or tree['expired'] is not False
                or tree['file'] != TESTED_RECORD_FILE or not core.integer(tree['artifact_id']) or tree['artifact_id']<1
                or tree['tree'] != commit['tree'] or tree['first_parent'] != expected_base
                or commit['sha'] != row['tested_commit'] or commit['parents'] != [expected_base,identity.head]
                or (row['event']=='merge_group' and commit['sha'] != identity.group)):
            raise Gap('executed_tree_or_parent_binding')
        jobs = [j for j in row['jobs'] if j['name']=='required-gate']
        if len(jobs) != 1:
            raise Gap('required_gate_missing_or_ambiguous')
        job = jobs[0]
        if (not core.integer(job['id']) or job['id']<1 or job['run_id'] != run or job['attempt'] != attempt or job['head'] != expected_head
                or job['status'] != 'completed' or not core.integer(job['completed_at'])
                or job['completed_at'] > self.at):
            raise Gap('job_attempt_head_or_execution')
        return core.Check(row['repository'],row['workflow'],'required-gate',row['app'],row['event'],
                          row['head'],row['base'],run,attempt,job['conclusion'],
                          self.evidence(identity,f'github:run/{run}/attempt/{attempt}/job/{job["id"]}/artifact/{tree["artifact_id"]}',
                                   job['completed_at'],job['completed_at']+CI_AGE))

    def capture(self) -> core.Snapshot:
        c,g = self.config,self.github
        repo = g.one('repository',shadow.REPO)
        if not core.integer(repo.get('id')) or repo != dict(id=c.repository_id,full_name=shadow.REPO,default_branch='main'):
            raise Gap('repository_pin')
        pull,main,card = g.one('pull'),g.one('main','main'),self.board.card()
        if (pull['number'] != c.pr or pull['base_ref'] != 'main'
                or pull['head_repository_id'] != c.repository_id or card['id'] != c.card_id
                or main['ref'] != 'main' or pull['base'] != main['sha']):
            raise Gap('pull_main_or_card_identity')
        self._fence('card',card['revision'],card)
        timeline,reviews,threads = [g.collection(name) for name in ['timeline','reviews','threads']]
        if any(r['pr'] != c.pr or r['repository_id'] != c.repository_id for r in reviews):
            raise Gap('foreign_review')
        if any(not core.integer(e['at']) or e['at'] > self.at for e in timeline):
            raise Gap('future_timeline')
        queue = g.one('queue') if c.stage=='queued_finality' else None
        runs = g.collection('ci')
        required = {'pull_request'} | ({'merge_group'} if queue else set())
        if len(runs) != len(required) or {r['event'] for r in runs} != required:
            raise Gap('required_ci_set')
        tested_base = next(r['base'] for r in runs if r['event']=='pull_request')
        self.identity = identity = core.Identity(c.stage,shadow.REPO,c.pr,pull['head'],tested_base,
                                                 queue['group'] if queue else '',
                                                 queue['parents'][0] if queue else '',
                                                 queue['parents'] if queue else [])
        if not identity.valid():
            raise Gap('immutable_candidate_or_group')
        if queue:
            if (queue['pr'] != c.pr or not queue['id'] or queue['source_head'] != identity.head
                    or queue['parents'][0] != main['sha'] or queue['incarnation_complete'] is not True):
                raise Gap('queue_incarnation')
            group = g.one('commit',identity.group)
            if group['sha'] != identity.group or group['parents'] != identity.parents:
                raise Gap('queue_commit_parents')
        elif tested_base != main['sha']:
            raise Gap('pre_enqueue_tested_base_moved')
        checks = [self._check_ci(row,identity) for row in runs]
        if (card['repository'] != shadow.REPO or card['pr'] != c.pr or card['declared_head'] != identity.head
                or not all(isinstance(card[name],list) for name in ['holds','blockers','claims','dependencies'])):
            raise Gap('board_declaration_scope_or_claims')
        if not all(card[name] is True for name in ['holds_complete','claims_complete','dependencies_complete']):
            raise Gap('incomplete_board_declarations')
        dependencies = []
        dependency_fences = []
        applicable_base = identity.group_base if queue else identity.base
        for dep in card['dependencies']:
            merged = g.one('dependency',str(dep['pr']))
            if (merged['pr'] != dep['pr'] or merged['repository_id'] != c.repository_id
                    or merged['merged'] is not True or merged['parents'][1:] != [merged['head']]):
                raise Gap('dependency_merge_provenance')
            if 'pr_id' in dep and (merged.get('pr_id') != dep['pr_id'] or merged['head'] != dep['head']):
                raise Gap('dependency_declared_identity_or_head_changed')
            commit = g.one('commit',merged['merge_commit'])
            if (commit['sha'] != merged['merge_commit'] or commit['parents'] != merged['parents']
                    or not core.SHA.fullmatch(commit['parents'][0])):
                raise Gap('dependency_commit_binding')
            ancestry = g.one('ancestry',merged['merge_commit']+':'+applicable_base)
            if ancestry != dict(merge=merged['merge_commit'],base=applicable_base,ancestor=True):
                raise Gap('dependency_not_in_candidate_base_ancestry')
            dependency_fences.append((dep['pr'],merged,commit,ancestry))
            dependencies.append(core.Dependency(dep['pr'],dep['head'],merged['head'],
                                                self.evidence(identity,'github:merged-pr/'+str(dep['pr']),
                                                         min(self.reads.times),min(self.reads.times)+MAX_AGE)))
        private = self.owner.receipts()
        self._fence('owner',private['sequence'],private)
        approval = private['authorization']
        coverage = dict(card_id=card['id'],card_revision=card['revision'],
                        timeline=core.digest(timeline),reviews=core.digest(reviews),threads=core.digest(threads))
        if (private['hold_coverage'] != coverage or private['holds_complete'] is not True
                or approval['action'] != ('finalize' if queue else 'enqueue')
                or not approval['reference'] or private['core_version'] != core.VERSION):
            raise Gap('owner_scope_action_or_hold_coverage')
        dismissed = {e['review_id'] for e in timeline if e['event']=='review_dismissed'}
        blockers = list(card['blockers'])
        blockers.extend('review:'+str(r['id']) for r in reviews
                        if r['state']=='CHANGES_REQUESTED' and r['id'] not in dismissed)
        for thread in threads:
            if type(thread['resolved']) is not bool or type(thread['blocking']) is not bool:
                raise Gap('unknown_thread_state')
            if thread['blocking'] and not thread['resolved']:
                blockers.append('thread:'+str(thread['id']))
        candidates = [r for r in reviews if r['state']=='APPROVED' and r['id'] not in dismissed
                      and r['head']==identity.head and r['pr']==c.pr
                      and r['repository_id']==c.repository_id and core.integer(r['submitted_at'])
                      and r['submitted_at'] <= self.at]
        unknown = self.evidence(identity,'unknown:independent-review',self.at,self.at+MAX_AGE,origin='unknown')
        review = core.Attestation(None,None,unknown)
        if candidates:
            r = max(candidates,key=lambda row:(row['submitted_at'],str(row['id'])))
            review = core.Attestation(r['actor'],True,self.evidence(identity,'github:review/'+str(r['id']),
                                      r['submitted_at'],r['submitted_at']+REVIEW_AGE))
        elif private['review_receipt'] is not None:
            if private['review_receipt']['action'] != 'review':
                raise Gap('codex_receipt_action')
            review = stamp(private['review_receipt'],identity,self.at,self.owner_origin)
        link = None
        if queue:
            original = private['original_intent']
            if (original['snapshot_hash'] != core.digest(original['snapshot'])
                    or original['key'] != core.snapshot(original['snapshot']).identity.key):
                raise Gap('original_intent_receipt_hash')
            if not original['reference']:
                raise Gap('missing_original_reference')
            if identity.group_base != identity.base and private['base_advance']['action'] != 'advance_base':
                raise Gap('wrong_base_advance_action')
            advance = stamp(private['base_advance'],identity,self.at,self.owner_origin)
            link = core.IntentLink(original['key'],original['decided_at'],core.snapshot(original['snapshot']),
                                   self.evidence(identity,'owner:original/'+original['reference'],
                                            original['attested_at'],original['expires_at'],original['operation'],self.owner_origin),advance)
        for dep_pr,merged,commit,ancestry in dependency_fences:
            if (g.one('dependency',str(dep_pr)) != merged
                    or g.one('commit',merged['merge_commit']) != commit
                    or g.one('ancestry',merged['merge_commit']+':'+applicable_base) != ancestry):
                raise Gap('dependency_fence_changed')
        for name,first in [('timeline',timeline),('reviews',reviews),('threads',threads),('ci',runs)]:
            if first != g.collection(name):
                raise Gap('collection_fence_changed:'+name)
        # Fence every mutable authority after the other reads, not just the PR head.
        if (pull != g.one('pull') or main != g.one('main','main') or card != self.board.card()
                or self.owner.fence() != dict(sequence=private['sequence'],hash=core.digest(private))):
            raise Gap('identity_or_authority_fence_changed')
        if (min(self.reads.times) < self.previous.get('last_capture',0)
                or card['revision'] < self.previous.get('card_revision',0)
                or private['sequence'] < self.previous.get('owner_revision',0)):
            raise Gap('late_authority_capture')
        return core.Snapshot(identity,self.revision,pull['open'],pull['draft'],pull['conflicted'],
                             pull['author'],'integration-observer',card['holds']+private['holds'],blockers,
                             self.evidence(identity,'adapter:capture',min(self.reads.times),min(self.reads.times)+MAX_AGE),
                             review,stamp(approval,identity,self.at,self.owner_origin),checks,dependencies,link)

    def read(self) -> tuple[core.Policy,list[shadow.Observation]]:
        try:
            snapshot = self.capture()
            shadow.normalize(dict(id='validate-source-shape',observed_at=self.at,snapshot=asdict(snapshot)))
        except (Gap,KeyError,TypeError,ValueError,IndexError) as exc:
            self.gaps = [exc.code if isinstance(exc,Gap) else 'malformed_source:'+type(exc).__name__]
            self.retry_after = exc.retry_after if isinstance(exc,Gap) else 0
            e = evidence(self.identity,'adapter:incomplete',self.at,self.at+MAX_AGE,origin='unknown')
            snapshot = core.Snapshot(self.identity,self.revision,None,None,None,None,'integration-observer',
                                     None,self.gaps,e,core.Attestation(None,None,e),core.Attestation(None,None,e),[],None,None)
        ticket = core.digest(dict(repository=self.config.repository,pr=self.config.pr,stage=self.config.stage,capture_id=self.config.capture_id))
        observation = shadow.normalize(dict(id='capture:'+ticket,observed_at=self.at,snapshot=asdict(snapshot)))
        return self.policy,[observation]


@contextmanager
def writer_lock(db: Path) -> Iterator[None]:
    """One local writer; kernel releases advisory lock on crash, no stale lease."""
    with open(str(db)+'.observer.lock','a') as lock:
        try:
            fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
        except BlockingIOError as exc:
            raise Gap('observer_writer_busy') from exc
        try:
            yield
        finally:
            fcntl.flock(lock,fcntl.LOCK_UN)


def save_state(path: Path, state: dict) -> None:
    """Atomic pending/checkpoint publication, always after the appropriate boundary."""
    temporary = Path(str(path)+'.tmp')
    fd = os.open(temporary,os.O_WRONLY|os.O_CREAT|os.O_TRUNC,0o600)
    with os.fdopen(fd,'w') as stream:
        stream.write(core.canonical(state));stream.flush();os.fsync(stream.fileno())
    os.replace(temporary,path)
    directory = os.open(path.parent,os.O_RDONLY)
    try:
        os.fsync(directory)
    finally:
        os.close(directory)


def once(path: Path, db: Path, at: int, crash: str | None = None) -> dict:
    """Capture once or safely replay the exact pending delivery; never operate live."""
    if path.stat().st_size > 16*MAX_BYTES:
        raise Gap('transport_file_size')
    document = shadow.read_json(path)
    if set(document) != {'version','fixture_only','config','replies'} or type(document['version']) is not int or document['version'] != VERSION or document['fixture_only'] is not True:
        raise Gap('only_synthetic_fake_transport_supported')
    config = core.record(Config,document['config']);config.validate()
    if not core.integer(at):
        raise Gap('explicit_time_required')
    return _commit_once(config,db,at,core.digest(document),
                        lambda revision,state:ObservationAdapter(config,FakeTransport(document['replies']),at,revision,state),
                        True,crash)


def _commit_once(config: Config, db: Path, at: int, document_hash: str,
                 source_factory: Callable[[int,dict],ObservationAdapter],fixture_only: bool,
                 crash: str | None = None, *, strict_delivery_binding: bool = False) -> dict:
    """One journal/commit/checkpoint path for fixture and injected service sources.

    Qualification requires exact active-profile binding before consuming any
    retained delivery. Legacy callers retain their existing conflict behavior.
    This guard runs under the writer lock, before source reads or journal/ledger
    writes; a mismatch must leave the pending delivery and all floors intact.
    """
    state_path = Path(str(db)+'.observer.json')
    scope = core.digest(dict(config={k:v for k,v in asdict(config).items() if k not in {'capture_id','stage'}},
                             core_version=core.VERSION,shadow_version=shadow.VERSION,adapter_version=VERSION,fixture_only=fixture_only))
    ticket = core.digest(dict(repository=config.repository,pr=config.pr,stage=config.stage,capture_id=config.capture_id))
    with writer_lock(db):
        if db.exists() and db.stat().st_size and not state_path.exists():
            raise Gap('existing_ledger_requires_its_checkpoint')
        state = shadow.read_json(state_path) if state_path.exists() else dict(scope=scope,revision=0,pending=None,frames={})
        if state['revision'] > 0 and (not db.exists() or not db.stat().st_size):
            raise Gap('committed_shadow_ledger_missing')
        if state['scope'] != scope:
            raise Gap('checkpoint_scope_mismatch')
        if strict_delivery_binding:
            pending = state['pending']
            cached = state['frames'].get(ticket)
            if (pending is not None and (
                    pending['document_hash'] != document_hash or pending['ticket'] != ticket
                    or pending['capture_id'] != config.capture_id or pending['stage'] != config.stage)
                    or cached is not None and cached['document_hash'] != document_hash):
                raise Gap('qualification_delivery_binding_mismatch')
        if at < state.get('last_at',0):
            raise Gap('observer_clock_rollback')
        if at < state.get('not_before',0):
            raise Gap('read_backoff_active')
        recovering = state['pending'] is not None
        new_reads = 0
        if state['pending'] is None:
            cached = state['frames'].get(ticket)
            if cached and cached['document_hash']==document_hash:
                observations,gaps,receipts,fences,retry_after = [],cached['gaps'],[],{},0
            else:
                if len(state['frames']) >= MAX_CAPTURES and cached is None:
                    raise Gap('checkpoint_retention_full')
                revision = cached['revision'] if cached else state['revision']+1
                source: shadow.ObservationSource = source_factory(revision,state)
                policy,observations = source.read()
                at = getattr(source,'evaluated_at',at)
                new_reads = len(source.reads.receipts)
                gaps,receipts,fences,retry_after = source.gaps,source.reads.receipts,source.fences,source.retry_after
            state['pending'] = dict(observations=[asdict(o) for o in observations],ticket=ticket,
                                    document_hash=document_hash,capture_id=config.capture_id,stage=config.stage,gaps=gaps,receipts=receipts,fences=fences,
                                    retry_after=retry_after,at=at)
            save_state(state_path,state)  # Exact delivery journal, not a committed checkpoint.
        pending = state['pending']
        observations = [shadow.normalize(row) for row in pending['observations']]
        if not db.exists():
            descriptor = os.open(db,os.O_CREAT|os.O_EXCL|os.O_WRONLY,0o600)
            os.close(descriptor)
        ledger = shadow.ShadowLedger(db,core.Policy(config.repository,config.reviewers,config.authorizers,fixture_only))
        try:
            result = ledger.cycle(observations,[],at,crash)
        finally:
            ledger.db.close()
        revision = max([state['revision']]+[o.snapshot.revision for o in observations])
        state['frames'].setdefault(pending['ticket'],dict(document_hash=pending['document_hash'],revision=revision,
                                                       source_receipts=pending['receipts'],gaps=pending['gaps']))
        # No checkpoint, authority floor or backoff advancement before ledger commit.
        state.update(last_capture=max(state.get('last_capture',0),pending['at']),last_at=at,
                     revision=revision,not_before=pending['at']+pending['retry_after'],pending=None)
        state.update(pending['fences'])
        save_state(state_path,state)
        return dict(version=VERSION,fixture_only=fixture_only,activation='disabled' if fixture_only else 'not_enabled_by_library',gaps=pending['gaps'],
                    processed_capture=pending['capture_id'],stage=pending['stage'],
                    delivery_mode='journal_recovery' if recovering else 'new_capture' if observations else 'cached_capture',
                    recovered_pending=recovering,new_reads=new_reads,
                    source_receipts=pending['receipts'],checkpoint=state['revision'],shadow=result)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--once',action='store_true',required=True)
    parser.add_argument('--opt-in',action='store_true',required=True)
    parser.add_argument('--fake-transport',type=Path,required=True)
    parser.add_argument('--db',type=Path,required=True)
    parser.add_argument('--at',type=int,required=True)
    parser.add_argument('--crash-at',choices=['before_commit','after_commit'],help=argparse.SUPPRESS)
    args = parser.parse_args()
    try:
        print(core.canonical(once(args.fake_transport,args.db,args.at,args.crash_at)))
    except (Gap,ValueError,KeyError,TypeError,OSError,sqlite3.Error) as exc:
        parser.exit(2,'observation rejected: '+str(exc)+'\n')


if __name__=='__main__':
    main()
