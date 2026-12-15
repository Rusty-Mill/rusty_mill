"""One-shot injected service source. No caller, credentials or live activation installed.

GitHub uses fixed provider reads, Board uses existing card_get, and private
receipts require a privileged authenticated verifier. Missing Board immutable
candidate declarations remain an explicit activation blocker.
"""
from __future__ import annotations

from dataclasses import asdict
from pathlib import Path
import zipfile
from typing import Any, Callable

import integration_replay as core
import integration_shadow as shadow
import integration_observe as adapter
from integration_readers import AuthorityBoundary, AuthorityRequest, GitHubReads, MillBoardReads, Unavailable


class ServiceTransport:
    fixture_only = False

    def __init__(self, config: adapter.Config, github: GitHubReads, board: MillBoardReads,
                 authority: AuthorityBoundary, clock: Callable[[],int]) -> None:
        if (github.repository_id,github.app_id,github.workflow_id)!=(config.repository_id,config.app_id,config.workflow_id):
            raise adapter.Gap('injected_reader_profile_mismatch')
        self.config,self.github,self.board,self.authority,self.clock=config,github,board,authority,clock
        github.calls=0;github.audit=[];github.pull_cache={}
        github.clock=clock;github.deadline=clock()+adapter.MAX_SPAN
        self.collections={}
        self.records={}
        self.private=None
        self.first_card=None
        self.first_owner=None
        self.last_card=None
        self.last_owner=None
        self.authority_request=None
        self.extra_receipts=[]

    def _guard(self) -> None:
        if self.clock()>self.github.deadline:raise Unavailable('service_admission_deadline')

    def _card(self, card_id: str) -> dict:
        self._guard()
        context=None
        if self.board.projection is not None:
            pull=self.records.get('github.pull',{})
            raw=self.github.pull_cache.get(self.config.pr,{})
            context=dict(repository=self.config.repository,repository_id=self.config.repository_id,
                         pr=self.config.pr,pr_id=raw.get('id'),head=pull.get('head'),base=pull.get('base'))
        result=self.board.card(card_id,context)
        self._guard()
        return result

    def _owner(self) -> dict:
        pull=self.records.get('github.pull')
        runs=self.collections.get('github.ci',[])
        group=self.records.get('github.queue')
        if pull is None or not runs:raise Unavailable('private_operation_context_unavailable')
        base=next(r['base'] for r in runs if r['event']=='pull_request')
        identity=core.Identity(self.config.stage,self.config.repository,self.config.pr,pull['head'],base,
                               group['group'] if group else '',group['parents'][0] if group else '',
                               group['parents'] if group else [])
        card=self.first_card
        coverage=dict(card_id=card['id'],card_revision=card['revision'],
                      **{name:core.digest(self.collections['github.'+name]) for name in ['timeline','reviews','threads']})
        self.authority_request=AuthorityRequest(self.config.repository,self.config.pr,self.config.stage,
                                               asdict(identity),self.clock(),coverage)
        self._guard()
        private=self.authority.snapshot(self.authority_request)
        self._guard()
        if private['revocations_complete'] is not True:raise Unavailable('private_revocation_coverage_incomplete')
        self.private=private
        return private

    def verified_owner_payload(self, record: dict) -> bool:
        return record is self.private

    def read(self, request: adapter.Read) -> dict:
        if (request.operation not in adapter.READS or request.repository!=self.config.repository
                or request.host!=adapter.HOSTS[request.operation.split('.')[0]]):
            raise adapter.Gap('service_read_scope')
        op=request.operation
        try:
            if op=='board.card':
                data=self._card(request.subject)
                if self.first_card is None:self.first_card=data
            elif op=='owner.verified_receipts':
                data=self._owner();self.first_owner=data
            elif op=='owner.fence':
                private=self._owner();data=dict(sequence=private['sequence'],hash=core.digest(private))
            elif op in {'github.timeline','github.reviews','github.threads','github.ci'}:
                if request.page==1:
                    name=op.split('.')[1]
                    self.collections[op]=(self.github.required_ci(self.config.pr,self.config.stage,self.records.get('github.queue'))
                                          if name=='ci' else getattr(self.github,name)(self.config.pr))
                rows=self.collections[op]
                begin=(request.page-1)*adapter.PAGE_SIZE
                data=rows[begin:begin+adapter.PAGE_SIZE]
                more=begin+adapter.PAGE_SIZE<len(rows)
                return self._reply(request,items=data,complete=not more,next_page=request.page+1 if more else None)
            else:
                name=op.split('.')[1]
                if name in {'repository','main'}:data=getattr(self.github,name)()
                elif name=='commit':data=self.github.commit(request.subject)
                elif name=='ancestry':data=self.github.ancestry(*request.subject.split(':'))
                elif name=='dependency':data=self.github.dependency(int(request.subject),exact_identity=self.board.projection is not None)
                else:data=getattr(self.github,name)(int(request.subject))
            self.records[op]=data
            return self._reply(request,record=data,complete=True,next_page=None)
        except (Unavailable,OSError,zipfile.BadZipFile,UnicodeError) as exc:
            code=str(exc) if isinstance(exc,Unavailable) else 'provider_response_or_transport_failure:'+type(exc).__name__
            if code.startswith('http_backoff:'):raise adapter.Gap('service_read_backoff',int(code.split(':')[1])) from exc
            raise adapter.Gap('unsupported_service_read:'+code) from exc

    def _reply(self, request: adapter.Read, **data: Any) -> dict:
        return dict(status=200,host=request.host,repository=self.config.repository,
                    repository_id=self.config.repository_id,capture_id=self.config.capture_id,
                    observed_at=self.clock(),**data)

    def finish(self) -> list[str]:
        """Fence revisions even if an unsupported join already blocked admission."""
        gaps=[]
        if self.first_card is not None:
            try:
                last=self._card(self.config.card_id);self.last_card=last
                self.extra_receipts.append(dict(operation='board.card.fence',hash=core.digest(last),observed_at=self.clock()))
                if last!=self.first_card:gaps.append('board_revision_or_content_changed_during_capture')
            except (Unavailable,KeyError,TypeError,ValueError):gaps.append('board_final_revision_unavailable')
        # This read does not manufacture an all-clear when the private interface
        # or candidate context is unavailable. If available, sequence is fenced
        # independently of the visible holds (including ABA changes).
        try:
            first=self.first_owner
            if first is None:
                first=self._owner();self.first_owner=first
            last=self._owner();self.last_owner=last
            self.extra_receipts.append(dict(operation='owner.revision.fence',hash=core.digest(last),observed_at=self.clock()))
            if last!=first:gaps.append('owner_revision_or_content_changed_during_capture')
        except (Unavailable,KeyError,TypeError,ValueError):gaps.append('private_authenticated_revision_fence_unavailable')
        return gaps


class ServiceObservationSource(adapter.ObservationAdapter):
    def __init__(self, config: adapter.Config, transport: ServiceTransport, started: int, revision: int, previous: dict) -> None:
        self.started=started
        super().__init__(config,transport,started+adapter.MAX_SPAN,revision,previous)
        transport.github.deadline=self.at

    def read(self) -> tuple[core.Policy,list[shadow.Observation]]:
        policy,observations=super().read()
        transport=self.reads.transport
        self.gaps.extend(transport.finish())
        if transport.first_card is not None:
            self.gaps.extend('unsupported_join:'+name for name in transport.first_card.get('unsupported',[]))
        self.reads.receipts.extend(transport.extra_receipts)
        self.reads.receipts.extend(dict({'operation':'github.raw'},**r) for r in transport.github.audit)
        for name,record,first,field in [('card',transport.last_card,transport.first_card,'revision'),
                                         ('owner',transport.last_owner,transport.first_owner,'sequence')]:
            if record is not None:
                try:
                    self._fence(name,record[field],record)
                    floor=max(self.previous.get(name+'_floor',0),record[field],first[field])
                    if first[field]==record[field] and first!=record:floor+=1
                    self.fences[name+'_floor']=floor
                except (adapter.Gap,KeyError,TypeError,ValueError) as exc:
                    self.gaps.append('service_revision_fence:'+str(exc))
        self.evaluated_at=transport.clock()
        if not core.integer(self.evaluated_at) or self.evaluated_at<self.started:
            self.gaps.append('service_capture_clock_invalid')
            self.evaluated_at=self.started
        elif self.evaluated_at>self.at:
            self.gaps.append('service_admission_deadline')
        raw=asdict(observations[0]);raw['observed_at']=self.evaluated_at
        if self.gaps:
            e=asdict(adapter.evidence(self.identity,'adapter:incomplete',self.evaluated_at,
                                     self.evaluated_at+adapter.MAX_AGE,origin='unknown'))
            raw['snapshot'].update(open=None,draft=None,conflicted=None,holds=None,blockers=self.gaps,
                                   state_evidence=e,review=dict(actor=None,approved=None,evidence=e),
                                   authorization=dict(actor=None,approved=None,evidence=e),checks=[],dependencies=None,intent_link=None)
        # Source facts retain original times; only the local diagnostic is stamped
        # at completion. Evaluator expiry therefore uses completion, not deadline.
        return policy,[shadow.normalize(raw)]


def observe_services(config: adapter.Config, db: Path, github: GitHubReads, board: MillBoardReads,
                     *, clock: Callable[[],int], authority: AuthorityBoundary | None = None,
                     opt_in: bool = False, once: bool = False, crash: str | None = None) -> dict:
    """Usable library entry with explicitly injected authorized clients and clock.

    Calling this against services needs separate activation authorization. No
    invocation, credential lookup, environment-variable fallback or loop exists.
    """
    if opt_in is not True or once is not True:raise adapter.Gap('explicit_one_shot_opt_in_required')
    config.validate()
    at=clock()
    if not core.integer(at):raise adapter.Gap('explicit_time_required')
    fingerprint=core.digest(dict(config=asdict(config),mode='injected-services-v1'))
    return adapter._commit_once(config,db,at,fingerprint,
        lambda revision,state:ServiceObservationSource(config,ServiceTransport(config,github,board,
            authority or AuthorityBoundary(),clock),at,revision,state),False,crash)
