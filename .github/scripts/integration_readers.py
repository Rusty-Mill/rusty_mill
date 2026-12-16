"""Production-shaped read-only clients; authentication/exchanges are injected.

Importing this module performs no I/O. No credentials are discovered. Tests use
raw provider-shaped fake exchanges. The default private authority boundary is
unavailable, not a fixture hash or a freely typed authorization assertion.
"""
from __future__ import annotations

import uuid

from dataclasses import dataclass, field
from datetime import datetime
import hashlib
import http.client
import json
import re
import ssl
from typing import Any, Callable, Protocol
from urllib.parse import parse_qs, urlencode, urlsplit

import integration_checkout as checkout

from ci_plan import TESTED_RECORD_FILE
import integration_replay as core

REPO='Rusty-Mill/rusty_mill'
HOST='api.github.com'
MAX_BODY=1024*1024
MAX_CALLS=160
MAX_PAGES=10
THREAD_QUERY='''query ObservationThreads($owner:String!,$name:String!,$number:Int!,$cursor:String){repository(owner:$owner,name:$name){id databaseId pullRequest(number:$number){reviewThreads(first:100,after:$cursor){nodes{id isResolved} pageInfo{hasNextPage endCursor}}}}}'''
QUEUE_QUERY='''query ObservationQueue($owner:String!,$name:String!,$cursor:String){repository(owner:$owner,name:$name){id databaseId mergeQueue{entries(first:100,after:$cursor){nodes{id pullRequest{number headRefOid} baseCommit{oid} headCommit{oid parents(first:3){nodes{oid} pageInfo{hasNextPage}}}} pageInfo{hasNextPage endCursor}}}}}'''


def allowed_get(target: str) -> bool:
    parsed=urlsplit(target)
    if parsed.scheme or parsed.netloc or parsed.fragment:return False
    prefix='/repos/'+REPO
    if parsed.path==prefix:return not parsed.query
    if not parsed.path.startswith(prefix+'/'):return False
    suffix=parsed.path[len(prefix):]
    full_sha=r'[0-9a-f]{40}'
    paths=[r'/pulls/[1-9][0-9]*',r'/pulls/[1-9][0-9]*/reviews',r'/issues/[1-9][0-9]*/timeline',
           r'/git/ref/heads/main',r'/git/commits/'+full_sha,r'/commits/'+full_sha+r'/check-runs',
           r'/actions/workflows/[1-9][0-9]*/runs',r'/actions/runs/[1-9][0-9]*',
           r'/actions/runs/[1-9][0-9]*/attempts/[1-9][0-9]*/jobs',
           r'/actions/runs/[1-9][0-9]*/artifacts',r'/actions/artifacts/[1-9][0-9]*/zip',
           r'/compare/'+full_sha+r'\.\.\.'+full_sha]
    if not any(re.fullmatch(p,suffix) for p in paths):return False
    args=parse_qs(parsed.query,keep_blank_values=True)
    expected={'per_page':'100','name':'tested-tree','check_name':'required-gate','filter':'latest'}
    for name,values in args.items():
        if len(values)!=1:return False
        value=values[0]
        if name in expected and value==expected[name]:continue
        if name=='page' and value.isdigit() and 1<=int(value)<=MAX_PAGES:continue
        if name=='head_sha' and re.fullmatch(full_sha,value):continue
        if name=='event' and value in {'pull_request','merge_group'}:continue
        return False
    return True


class Unavailable(ValueError):
    """A real read or provenance join cannot establish the requested fact."""


@dataclass(frozen=True)
class InjectedAuth:
    authorization: str = field(repr=False)

    def headers(self) -> dict[str,str]:
        if not self.authorization or any(c in self.authorization for c in '\r\n'):
            raise Unavailable('injected_auth_invalid')
        return {'Authorization':self.authorization,'Accept':'application/vnd.github+json',
                'X-GitHub-Api-Version':'2022-11-28','User-Agent':'rusty-mill-read-only-observer'}


@dataclass(frozen=True)
class Request:
    method: str
    host: str
    target: str
    headers: dict[str,str] = field(repr=False)
    body: bytes | None = None


@dataclass(frozen=True)
class Response:
    status: int
    headers: dict[str,str]
    body: bytes


class Exchange(Protocol):
    def __call__(self, request: Request) -> Response: ...


class HTTPSExchange:
    """An explicit HTTPS client with no discovery, redirect or retry behavior."""
    def __call__(self, request: Request) -> Response:
        if (request.host != HOST or request.method not in {'GET','POST'}
                or (request.method=='GET' and not allowed_get(request.target))
                or not request.target.startswith('/') or request.target.startswith('//')):
            raise Unavailable('http_scope')
        if request.method=='POST':
            try:
                document=json.loads(request.body);query=document['query'];variables=document['variables']
            except (TypeError,KeyError,ValueError) as exc:raise Unavailable('read_query_required') from exc
            if request.target!='/graphql' or query not in {THREAD_QUERY,QUEUE_QUERY}:
                raise Unavailable('graphql_mutation_or_unknown_query')
            if (variables.get('owner')!='Rusty-Mill' or variables.get('name')!='rusty_mill'
                    or set(variables)!={'owner','name','cursor'} | ({'number'} if query==THREAD_QUERY else set())
                    or (query==THREAD_QUERY and (not core.integer(variables['number']) or variables['number']<1))
                    or not (variables['cursor'] is None or isinstance(variables['cursor'],str))):
                raise Unavailable('graphql_repository_or_variable_scope')
        connection=http.client.HTTPSConnection(HOST,timeout=15,context=ssl.create_default_context())
        try:
            connection.request(request.method,request.target,body=request.body,headers=request.headers)
            response=connection.getresponse()
            data=response.read(MAX_BODY+1)
            if len(data)>MAX_BODY:raise Unavailable('http_body_budget')
            return Response(response.status,{k.lower():v for k,v in response.getheaders()},data)
        finally:connection.close()


def seconds(value: str | None) -> int:
    if not isinstance(value,str):raise Unavailable('source_time_missing')
    parsed=datetime.fromisoformat(value.replace('Z','+00:00'))
    if parsed.tzinfo is None:raise Unavailable('source_time_unzoned')
    return int(parsed.timestamp())


def sha(value: str) -> str:
    if not isinstance(value,str) or not core.SHA.fullmatch(value):raise Unavailable('source_sha')
    return value


@dataclass(frozen=True)
class ArchiveRequest:
    repository: str
    run_id: int
    artifact_id: int
    digest: str | None
    max_bytes: int
    deadline: int | None


class ArtifactArchives(Protocol):
    """Trusted exact-operation read; implementation must bound bytes and runtime.

    No auth header or redirect URL is passed here. No default downloader is
    installed. A separately authorized caller may inject an existing service.
    """
    def __call__(self, request: ArchiveRequest) -> bytes: ...


class DownloadArtifact(Protocol):
    def __call__(self, *, repo_full_name: str, artifact_id: int) -> dict: ...


class MaterializedArchive(Protocol):
    def __call__(self, reference: dict, *, max_bytes: int, deadline: int | None) -> bytes: ...


class ConnectorArtifactArchives:
    """Injection wrapper for existing github.download_workflow_artifact.

    The trusted connector owns its exact download/redirect operation. A trusted
    bounded materializer resolves its opaque file reference. Neither is called
    on import, discovered or installed here. References/URLs never enter audit
    records, exceptions, checkpoints or the ledger. This wrapper cannot enforce
    cancellation of injected clients; deadline violations invalidate admission.
    """
    def __init__(self, download: DownloadArtifact, materialize: MaterializedArchive,
                 *, clock: Callable[[],int] | None = None) -> None:
        self.download,self.materialize,self.clock=download,materialize,clock

    def _guard(self, request: ArchiveRequest) -> None:
        if request.deadline is not None:
            if self.clock is None:raise Unavailable('artifact_reader_clock_unavailable')
            if self.clock()>request.deadline:raise Unavailable('artifact_admission_deadline')

    def __call__(self, request: ArchiveRequest) -> bytes:
        if (request.repository!=REPO or not core.integer(request.artifact_id) or request.artifact_id<1
                or not core.integer(request.run_id) or request.run_id<1 or request.max_bytes!=MAX_BODY):
            raise Unavailable('artifact_read_scope')
        self._guard(request)
        try:
            result=self.download(repo_full_name=REPO,artifact_id=request.artifact_id)
        except Exception:
            raise Unavailable('artifact_reader_failed') from None
        self._guard(request)
        if not isinstance(result,dict) or result.get('artifact_id')!=request.artifact_id:
            raise Unavailable('artifact_download_identity')
        try:
            blob=self.materialize(result['file_uri'],max_bytes=request.max_bytes,deadline=request.deadline)
        except Exception:
            # Provider failures may contain signed URLs; never persist them.
            raise Unavailable('artifact_reader_failed') from None
        self._guard(request)
        if not isinstance(blob,bytes) or len(blob)>request.max_bytes:raise Unavailable('artifact_body_budget')
        return blob


class GitHubReads:
    """Fixed reads with an admission deadline, not cancellation of injected I/O.

    Exchanges need their own bounded runtime; the built-in socket timeout is an
    inactivity timeout. Late responses are unusable and no later read starts.
    """
    def __init__(self, exchange: Exchange, auth: InjectedAuth, repository_id: int,
                 app_id: int, workflow_id: int, *, archives: ArtifactArchives | None = None,
                 producer: checkout.ProducerBoundary | None = None) -> None:
        self.archives=archives
        self.producer=producer or checkout.ProducerBoundary()
        self.exchange,self.auth=exchange,auth
        self.repository_id,self.app_id,self.workflow_id=repository_id,app_id,workflow_id
        self.calls=0
        self.audit: list[dict[str,Any]]=[]
        self.pull_cache: dict[int,dict]={}
        self.clock: Callable[[],int] | None = None
        self.deadline: int | None = None

    def _request(self, target: str, *, query: str | None = None, variables: dict | None = None,
                 binary: bool = False) -> Any:
        if any(part in {'.','..'} for part in urlsplit(target).path.split('/')) or '%' in urlsplit(target).path:
            raise Unavailable('http_path_escape')
        if self.clock is not None and self.clock()>self.deadline:raise Unavailable('http_capture_deadline')
        if self.calls>=MAX_CALLS:raise Unavailable('http_read_budget')
        if query is None:
            if not allowed_get(target):
                raise Unavailable('http_repository_scope')
            method,body='GET',None
        else:
            if query not in {THREAD_QUERY,QUEUE_QUERY} or target!='/graphql':
                raise Unavailable('graphql_mutation_or_unknown_query')
            if variables['owner']!='Rusty-Mill' or variables['name']!='rusty_mill':
                raise Unavailable('graphql_repository_scope')
            method,body='POST',core.canonical(dict(query=query,variables=variables)).encode()
        self.calls+=1
        reply=self.exchange(Request(method,HOST,target,self.auth.headers(),body))
        if self.clock is not None and self.clock()>self.deadline:raise Unavailable('http_capture_deadline')
        self.audit.append(dict(method=method,host=HOST,target=target,status=reply.status,
                               body_hash=core.digest(reply.body.hex())))
        if reply.status in {429,503}:
            delay=reply.headers.get('retry-after','')
            if not delay.isdigit() or not 1<=int(delay)<=60:raise Unavailable('http_retry_after_unbounded')
            raise Unavailable('http_backoff:'+delay)
        if 300<=reply.status<400:raise Unavailable('cross_host_or_other_redirect_refused')
        if reply.status!=200:raise Unavailable('http_status:'+str(reply.status))
        if len(reply.body)>MAX_BODY:raise Unavailable('http_body_budget')
        if binary:return reply.body
        data=json.loads(reply.body)
        if isinstance(data,dict) and data.get('errors'):raise Unavailable('graphql_partial_errors')
        return data,reply.headers

    def get(self, suffix: str) -> dict:
        data,_=self._request('/repos/'+REPO+suffix)
        return data

    def pages(self, suffix: str, key: str | None = None) -> list[dict]:
        result={};total=None
        for page in range(1,MAX_PAGES+1):
            separator='&' if '?' in suffix else '?'
            target='/repos/'+REPO+suffix+separator+urlencode(dict(per_page=100,page=page))
            data,headers=self._request(target)
            rows=data[key] if key else data
            if key:
                count=data['total_count']
                if not core.integer(count) or count<0 or (total is not None and count!=total):
                    raise Unavailable('provider_collection_count_changed_or_missing')
                total=count
            if not isinstance(rows,list) or len(rows)>100:raise Unavailable('invalid_provider_page')
            for row in rows:
                identity=str(row['id'])
                if identity in result and result[identity]!=row:raise Unavailable('provider_overlap_conflict')
                result[identity]=row
            link=headers.get('link','')
            if 'rel="next"' not in link:
                if total is not None and len(result)!=total:raise Unavailable('provider_collection_incomplete')
                return [result[k] for k in sorted(result)]
            match=re.search(r'<([^>]+)>; rel="next"',link)
            if not match:raise Unavailable('invalid_provider_link')
            url=urlsplit(match.group(1))
            expected='/repos/'+REPO+suffix+separator+urlencode(dict(per_page=100,page=page+1))
            if url.scheme!='https' or url.netloc!=HOST or url.path+'?'+url.query!=expected:
                raise Unavailable('foreign_or_inconsistent_page_link')
        raise Unavailable('provider_page_budget')

    def repository(self) -> dict:
        raw=self.get('')
        if raw['id']!=self.repository_id or raw['full_name']!=REPO:raise Unavailable('repository_identity')
        return dict(id=raw['id'],full_name=raw['full_name'],default_branch=raw['default_branch'])

    def pull(self, number: int) -> dict:
        if not core.integer(number) or number<1:raise Unavailable('pull_number')
        raw=self.get('/pulls/'+str(number))
        if (raw['number']!=number or raw['base']['repo']['id']!=self.repository_id
                or raw['base']['repo']['full_name']!=REPO):raise Unavailable('pull_repository_identity')
        self.pull_cache[number]=raw
        mergeable=raw['mergeable']
        return dict(number=number,base_ref=raw['base']['ref'],head_repository_id=raw['head']['repo']['id'],
                    head=sha(raw['head']['sha']),base=sha(raw['base']['sha']),open=raw['state']=='open',
                    draft=raw['draft'],conflicted=None if mergeable is None else not mergeable,
                    author=raw['user']['login'],state_revision=raw['updated_at'],
                    merge_commit=raw['merge_commit_sha'])

    def main(self) -> dict:
        raw=self.get('/git/ref/heads/main')
        if raw['ref']!='refs/heads/main' or raw['object']['type']!='commit':raise Unavailable('main_ref_identity')
        return dict(ref='main',sha=sha(raw['object']['sha']))

    def commit(self, value: str) -> dict:
        raw=self.get('/git/commits/'+sha(value))
        if raw['sha']!=value:raise Unavailable('commit_identity')
        return dict(sha=sha(raw['sha']),tree=sha(raw['tree']['sha']),parents=[sha(p['sha']) for p in raw['parents']])

    def reviews(self, number: int) -> list[dict]:
        if not core.integer(number) or number<1:raise Unavailable('pull_number')
        result=[]
        for r in self.pages(f'/pulls/{number}/reviews'):
            if r['pull_request_url']!=f'https://api.github.com/repos/{REPO}/pulls/{number}':
                raise Unavailable('review_pull_identity')
            result.append(dict(id=r['id'],pr=number,repository_id=self.repository_id,actor=r['user']['login'],
                               head=sha(r['commit_id']),state=r['state'],submitted_at=seconds(r['submitted_at'])))
        return result

    def timeline(self, number: int) -> list[dict]:
        result=[]
        for e in self.pages(f'/issues/{number}/timeline'):
            # Comments are not approvals and their private/free text is not projected.
            row=dict(id=e['id'],event=e['event'],at=seconds(e['created_at']))
            if e['event']=='review_dismissed':row['review_id']=e['dismissed_review']['review_id']
            result.append(row)
        return result

    def _graphql(self, query: str, number: int | None = None) -> list[dict]:
        result={};cursor=None
        for _ in range(MAX_PAGES):
            variables=dict(owner='Rusty-Mill',name='rusty_mill',cursor=cursor)
            if number is not None:variables['number']=number
            raw,_=self._request('/graphql',query=query,variables=variables)
            repo=raw['data']['repository']
            if repo['databaseId']!=self.repository_id:raise Unavailable('graphql_repository_identity')
            connection=repo['pullRequest']['reviewThreads'] if query==THREAD_QUERY else repo['mergeQueue']['entries']
            for node in connection['nodes']:
                key=node['id']
                if key in result and result[key]!=node:raise Unavailable('graphql_overlap_conflict')
                result[key]=node
            info=connection['pageInfo']
            if info['hasNextPage'] is False:return [result[k] for k in sorted(result)]
            if info['hasNextPage'] is not True or not info['endCursor'] or info['endCursor']==cursor:
                raise Unavailable('graphql_incomplete_cursor')
            cursor=info['endCursor']
        raise Unavailable('graphql_page_budget')

    def threads(self, number: int) -> list[dict]:
        # All unresolved threads conservatively block; no text/summary interpretation.
        return [dict(id=n['id'],resolved=n['isResolved'],blocking=True) for n in self._graphql(THREAD_QUERY,number)]

    def queue(self, number: int) -> dict:
        entries=[n for n in self._graphql(QUEUE_QUERY) if n['pullRequest']['number']==number]
        if len(entries)!=1:raise Unavailable('queue_entry_missing_or_ambiguous')
        e=entries[0];head=e['headCommit']
        if head is None or head['parents']['pageInfo']['hasNextPage'] is not False:
            raise Unavailable('queue_head_or_parents_incomplete')
        parents=[sha(p['oid']) for p in head['parents']['nodes']]
        if len(parents)!=2 or parents[0]!=e['baseCommit']['oid'] or parents[1]!=e['pullRequest']['headRefOid']:
            raise Unavailable('queue_ordered_parent_binding')
        return dict(id=e['id'],pr=number,group=sha(head['oid']),parents=parents,
                    source_head=parents[1],incarnation_complete=True)

    def dependency(self, number: int, *, exact_identity: bool = False) -> dict:
        self.pull(number);r=self.pull_cache[number]
        if r['merged'] is not True or not r['merged_at']:raise Unavailable('dependency_not_merged')
        commit=self.commit(sha(r['merge_commit_sha']))
        if commit['parents'][1:]!=[r['head']['sha']]:raise Unavailable('dependency_source_parent_unproven')
        if exact_identity and (not core.integer(r.get('id')) or r['id']<=0):raise Unavailable('dependency_native_identity_unavailable')
        identity=dict(pr_id=r['id']) if exact_identity else {}
        return dict(**identity,pr=number,repository_id=self.repository_id,head=sha(r['head']['sha']),merged=True,
                    merge_commit=commit['sha'],parents=commit['parents'],provider_revision=r['updated_at'])

    def ancestry(self, merge: str, base: str) -> dict:
        raw=self.get('/compare/'+sha(merge)+'...'+sha(base))
        proven=(raw['status'] in {'ahead','identical'} and raw['base_commit']['sha']==merge
                and raw['merge_base_commit']['sha']==merge)
        return dict(merge=merge,base=base,ancestor=proven)

    def required_ci(self, number: int, stage: str, group: dict | None) -> list[dict]:
        pull=self.pull_cache[number]
        events=[('pull_request',pull['head']['sha'])]
        if stage=='queued_finality':
            if group is None:raise Unavailable('group_identity_missing')
            events.append(('merge_group',group['group']))
        return [self._required_run(event,head,pull) for event,head in events]

    def _required_run(self, event: str, head: str, pull: dict) -> dict:
        head=sha(head)
        checks=self.pages(f'/commits/{head}/check-runs?check_name=required-gate&filter=latest','check_runs')
        authorized=[c for c in checks if c['name']=='required-gate' and c['app']['id']==self.app_id]
        if len(authorized)!=1:raise Unavailable('latest_authorized_gate_ambiguous_or_missing')
        check=authorized[0]
        if check['head_sha']!=head or check['app']['slug']!='github-actions':raise Unavailable('gate_head_or_app')
        runs=self.pages(f'/actions/workflows/{self.workflow_id}/runs?head_sha={head}&event={event}','workflow_runs')
        candidates=[r for r in runs if r['workflow_id']==self.workflow_id and r['head_sha']==head and r['event']==event]
        if not candidates:raise Unavailable('authorized_run_missing')
        if not all(core.integer(r['run_number']) and r['run_number']>0 for r in candidates):
            raise Unavailable('run_sequence_unavailable')
        latest=max(candidates,key=lambda r:r['run_number'])
        if sum(r['run_number']==latest['run_number'] for r in candidates)!=1:raise Unavailable('run_sequence_ambiguous')
        if latest['check_suite_id']!=check['check_suite']['id']:raise Unavailable('old_gate_newer_authorized_run')
        run=self.get('/actions/runs/'+str(latest['id']))
        for key in ['id','run_number','run_attempt','head_sha','event','workflow_id','check_suite_id']:
            if run[key]!=latest[key]:raise Unavailable('run_attempt_or_identity_changed')
        if (run['repository']['id']!=self.repository_id or run['repository']['full_name']!=REPO
                or run['path']!='.github/workflows/ci.yml'):raise Unavailable('run_repository_or_workflow')
        attempt=run['run_attempt']
        if not core.integer(attempt) or attempt<1:raise Unavailable('run_attempt_unavailable')
        jobs=self.pages(f'/actions/runs/{run["id"]}/attempts/{attempt}/jobs','jobs')
        gate=[j for j in jobs if j['name']=='required-gate']
        if len(gate)!=1:raise Unavailable('attempt_gate_ambiguous')
        job=gate[0]
        expected=f'https://api.github.com/repos/{REPO}/check-runs/{check["id"]}'
        if (job['check_run_url']!=expected or job['run_id']!=run['id'] or job['run_attempt']!=attempt
                or job['head_sha']!=head or job['status']!='completed' or check['status']!='completed'
                or job['conclusion']!=check['conclusion']):raise Unavailable('latest_gate_attempt_binding')
        if run.get('status')!='completed' or run.get('conclusion')!='success':
            raise Unavailable('latest_run_not_successful')
        artifacts=self.pages(f'/actions/runs/{run["id"]}/artifacts?name=tested-tree','artifacts')
        artifacts=[a for a in artifacts if a['name']=='tested-tree']
        if len(artifacts)!=1 or artifacts[0]['expired'] is not False:
            raise Unavailable('tested_artifact_ambiguous_or_missing')
        artifact=artifacts[0];binding=artifact['workflow_run']
        if binding['id']!=run['id'] or binding['repository_id']!=self.repository_id or binding['head_sha']!=head:
            raise Unavailable('artifact_run_binding')
        if not core.integer(artifact['id']) or artifact['id']<1:raise Unavailable('artifact_identity')
        size=artifact['size_in_bytes']
        if not core.integer(size) or not 0<size<=MAX_BODY:raise Unavailable('artifact_metadata_size_budget')
        if self.archives is None:raise Unavailable('artifact_download_reader_unavailable')
        digest=artifact.get('digest')
        if digest is not None and (not isinstance(digest,str) or not re.fullmatch(r'sha256:[0-9a-f]{64}',digest)):
            raise Unavailable('artifact_archive_digest_unsupported')
        if self.clock is not None and self.clock()>self.deadline:raise Unavailable('artifact_admission_deadline')
        try:
            blob=self.archives(ArchiveRequest(REPO,run['id'],artifact['id'],digest,MAX_BODY,self.deadline))
        except Unavailable:raise
        except Exception:
            raise Unavailable('artifact_reader_failed') from None
        if self.clock is not None and self.clock()>self.deadline:raise Unavailable('artifact_admission_deadline')
        if not isinstance(blob,bytes) or len(blob)>MAX_BODY:raise Unavailable('artifact_body_budget')
        actual='sha256:'+hashlib.sha256(blob).hexdigest()
        if digest is not None and actual!=digest:raise Unavailable('artifact_archive_digest_mismatch')
        self.audit.append(dict(operation='artifact.archive',repository=REPO,run_id=run['id'],
                               artifact_id=artifact['id'],archive_digest=actual,provider_digest=digest))
        context=dict(repository=REPO,repository_id=self.repository_id,workflow_id=self.workflow_id,
                     workflow=run['path'],event=event,provider_head=head,run_id=run['id'],attempt=attempt)
        try:
            record,tree,base=checkout.archive_record(blob)
            tested=checkout.verify_record(record,context,jobs,job,tree,base,pull['head']['sha'])
            if any(seconds(j['completed_at'])>seconds(job['completed_at']) for j in jobs):
                raise Unavailable('required_work_completed_after_gate')
            self.producer.authenticate(checkout.producer_request(context,artifact['id'],blob,record),record)
        except (ValueError,KeyError,TypeError) as exc:
            raise Unavailable(str(exc)) from None
        if self.clock is not None and self.clock()>self.deadline:raise Unavailable('artifact_admission_deadline')
        # The manifest names the actual checkout. The current PR synthetic merge
        # ref is mutable and is neither the run head nor proof of execution.
        commit=self.commit(sha(tested['commit']))
        if commit!=dict(sha=tested['commit'],tree=tree,parents=[base,pull['head']['sha']]):
            raise Unavailable('historical_pr_tested_commit_anchor_unavailable')
        if event=='merge_group' and commit['sha']!=head:raise Unavailable('group_tested_checkout')
        # Detect a newer attempt/run admitted while materializing/verifying.
        final=self.get('/actions/runs/'+str(run['id']))
        for key in ['id','run_number','run_attempt','head_sha','event','workflow_id','check_suite_id','status','conclusion']:
            if final[key]!=run[key]:raise Unavailable('run_advanced_during_checkout_join')
        current=self.pages(f'/actions/workflows/{self.workflow_id}/runs?head_sha={head}&event={event}','workflow_runs')
        applicable=[r for r in current if r['workflow_id']==self.workflow_id and r['head_sha']==head and r['event']==event]
        if (not applicable or any(not core.integer(r['run_number']) for r in applicable)
                or max(r['run_number'] for r in applicable)!=run['run_number']
                or sum(r['run_number']==run['run_number'] for r in applicable)!=1
                or any(r['id']!=run['id'] or r['run_attempt']!=attempt
                       for r in applicable if r['run_number']==run['run_number'])):
            raise Unavailable('run_advanced_during_checkout_join')
        return dict(id=run['id'],run_id=run['id'],attempt=attempt,repository_id=self.repository_id,repository=REPO,
                    workflow_id=self.workflow_id,workflow=run['path'],app_id=self.app_id,app=check['app']['slug'],
                    event=event,head=head,base=base,tested_commit=commit['sha'],required_binding_complete=True,
                    jobs_complete=True,tested_tree=dict(run_id=run['id'],attempt=attempt,expired=False,
                        file=TESTED_RECORD_FILE,artifact_id=artifact['id'],tree=tree,first_parent=base,
                        checkout_file=checkout.CHECKOUT_FILE,archive_digest=actual,parents=commit['parents']),
                    checkout_manifest_digest=hashlib.sha256(checkout.canonical(record)).hexdigest(),
                    required_jobs=record['jobs'],
                    jobs=[dict(id=job['id'],run_id=job['run_id'],attempt=job['run_attempt'],head=job['head_sha'],
                               name=job['name'],status=job['status'],conclusion=job['conclusion'],
                               completed_at=seconds(job['completed_at']))])


class CardGet(Protocol):
    def __call__(self, operation: str, arguments: dict[str,Any]) -> dict[str,Any]: ...


class MillBoardReads:
    """Use existing authenticated card_get only. No Board HTTP endpoint invented."""
    def __init__(self, call: CardGet, *, projection: Callable | None = None) -> None:
        self.call,self.projection=call,projection

    def card(self, card_id: str, context: dict | None = None) -> dict:
        raw=self.call('card_get',dict(id=card_id,history='all'))
        card=raw['card']
        if raw.get('comments_omitted') or card['project']!='rusty_mill':raise Unavailable('board_history_or_scope')
        if card['id']!=card_id and str(card.get('number'))!=card_id:raise Unavailable('board_card_identity')
        if not core.integer(card['rev']):raise Unavailable('board_revision')
        resolved={c['resolves'] for c in card['comments'] if c.get('resolves')}
        blockers=['board-comment:'+str(c['id']) for c in card['comments']
                  if c.get('kind') in {'blocker','question'} and c.get('id') not in resolved]
        if card.get('log_blocked') is True:blockers.append('board-log-blocked')
        if self.projection is not None:
            if context is None:raise Unavailable('board_projection_context_unavailable')
            projection=self.projection(dict(id=card['id'],revision=card['rev'],context=context))
            facts=board_projection(projection,card,context)
            return dict(id=card_id,revision=card['rev'],**facts,blockers=blockers,
                        claims=[] if card['claim'] is None else [card['claim']],claims_complete=True,
                        raw_card_hash=core.digest(card),unsupported=[])
        # Existing scope is human text and deps are card UUIDs. They cannot be
        # promoted to immutable PR/head declarations or permission to proceed.
        return dict(id=card_id,revision=card['rev'],repository=None,pr=None,declared_head=None,
                    holds=None,blockers=blockers,claims=[] if card['claim'] is None else [card['claim']],
                    dependencies=None,holds_complete=False,claims_complete=True,dependencies_complete=False,
                    raw_card_hash=core.digest(card),unsupported=['board_candidate_head_declaration',
                        'board_explicit_hold_coverage','board_dependency_pr_head_declarations'])


def board_projection(p: dict, card: dict, context: dict) -> dict:
    """Validate bounded authenticated source facts, without deciding eligibility.

    Only a privileged injected read can supply the unregistered P1A model. The
    old card_get path stays unknown. A projection must match its complete raw
    card history at the same revision; no summary/truncated answer proves empty.
    """
    try:
        if (set(p)!={'source','card_id','revision','coverage','complete','candidate','dependencies','holds','history'}
                or p['source']!='mill-board-pr-v1' or p['complete'] is not True
                or p['card_id']!=card['id'] or p['coverage']!=[card['id']]
                or not core.integer(p['revision']) or p['revision']!=card['rev']
                or p['history']!=card['pr_source']['history'] or card['pr_source']['source']!=p['source']
                or not 0<len(p['history'])<128):raise ValueError()
        c=p['candidate'];pull=c['pull']
        if (set(c)!={'pull','head','target','base'} or set(pull)!={'repository','repository_id','pr','pr_id'}
                or pull!={k:context[k] for k in pull} or any(not core.integer(pull[k]) or pull[k]<=0 for k in ['repository_id','pr','pr_id'])
                or c['head']!=context['head'] or c['target']!='main'
                or (c['base'] is not None and c['base']!=context['base'])):raise ValueError()
        placements={};last=0;seen=set();declaration=None
        for record in p['history']:
            if set(record)!={'update','actor','at_ms','revision'}:raise ValueError()
            u=record['update'];revision=record['revision']
            if (set(u)!={'id','if_rev','change'} or not isinstance(record['actor'],str) or not record['actor'] or not core.integer(record['at_ms'])
                    or not core.integer(revision) or not core.integer(u['if_rev'])
                    or revision!=u['if_rev']+1 or not last<revision<=p['revision']
                    or u['id'] in seen or not uuid.UUID(u['id']).int):raise ValueError()
            seen.add(u['id']);last=revision;change=u['change'];kind=change['kind']
            if kind=='declare':
                if set(change)!={'kind','candidate','coverage','dependencies'} or change['coverage']!=p['coverage']:raise ValueError()
                if declaration is not None and declaration['candidate']['pull']!=change['candidate']['pull']:raise ValueError()
                declaration=change
            elif kind=='place':
                if (set(change)!={'kind','head','reason'} or declaration is None or not change['reason'].strip()
                        or len(change['reason'].encode())>1024 or (change['head'] is not None and not core.SHA.fullmatch(change['head']))):raise ValueError()
                placements[u['id']]=change['head']
            elif kind=='release':
                if set(change)!={'kind','placement'} or change['placement'] not in placements:raise ValueError()
                del placements[change['placement']]
            else:raise ValueError()
        if declaration is None or declaration['candidate']!=c or declaration['dependencies']!=p['dependencies']:raise ValueError()
        holds=sorted(k for k,h in placements.items() if h is None or h==c['head'])
        if p['holds']!=holds or not isinstance(p['dependencies'],list) or len(p['dependencies'])>128:raise ValueError()
        deps=p['dependencies'];edges=[d['card'] for d in deps]
        if len(set(edges))!=len(edges) or set(edges)!=set(card['deps']) or len(card['deps'])!=len(edges):raise ValueError()
        pulls=set();pull_ids=set()
        for d in deps:
            if (set(d)!={'card','pull','head'} or d['card']==card['id'] or not uuid.UUID(d['card']).int
                    or set(d['pull'])!=set(pull) or d['pull']['repository']!=pull['repository']
                    or d['pull']['repository_id']!=pull['repository_id'] or not core.integer(d['pull']['pr_id'])
                    or d['pull']['pr_id']<=0 or not core.integer(d['pull']['pr']) or d['pull']['pr']<=0
                    or d['pull']['pr']==pull['pr'] or d['pull']['pr_id']==pull['pr_id']
                    or d['pull']['pr'] in pulls or d['pull']['pr_id'] in pull_ids or not core.SHA.fullmatch(d['head'])):raise ValueError()
            pulls.add(d['pull']['pr']);pull_ids.add(d['pull']['pr_id'])
        return dict(repository=pull['repository'],pr=pull['pr'],declared_head=c['head'],
                    holds=['board-hold:'+h for h in holds],holds_complete=True,dependencies_complete=True,
                    dependencies=[dict(pr=d['pull']['pr'],head=d['head'],pr_id=d['pull']['pr_id']) for d in deps])
    except (KeyError,TypeError,ValueError,AttributeError):raise Unavailable('board_projection_invalid_or_incomplete') from None


@dataclass(frozen=True)
class AuthorityRequest:
    repository: str
    pr: int
    stage: str
    operation: dict[str,Any]
    at: int
    hold_coverage: dict[str,Any]


class PrivateReceiptRead(Protocol):
    def __call__(self, request: AuthorityRequest) -> object: ...


class ReceiptVerifier(Protocol):
    issuer_id: str
    def verify(self, envelope: object, request: AuthorityRequest,
               issue: Callable[[dict],object]) -> object | None: ...


class _VerifiedAuthority:
    def __init__(self, payload: dict, capability: object) -> None:
        self.payload,self.capability=payload,capability


class AuthorityBoundary:
    """Privileged verifier injection, unavailable by default; never trust JSON flags.

    Only the configured verifier receives an issuance capability. A raw dict,
    issuer string, fixture digest or repo comment returned by a reader/verifier
    is not a verification result. Wiring a verifier is application trust setup,
    not an input-file option. No private protocol or crypto scheme is invented.
    """
    def __init__(self, reader: PrivateReceiptRead | None = None, verifier: ReceiptVerifier | None = None) -> None:
        self.reader,self.verifier=reader,verifier
        self._capability=object()

    def snapshot(self, request: AuthorityRequest) -> dict:
        if self.reader is None or self.verifier is None:raise Unavailable('private_authenticated_receipt_interface_unavailable')
        def issue(payload: dict) -> object:
            if payload['authorization']['issuer']!=self.verifier.issuer_id:
                raise Unavailable('verified_issuer_binding')
            if payload['authorization']['operation']!=request.operation:raise Unavailable('verified_operation_binding')
            if 'fixture_verified_hash' in payload:raise Unavailable('fixture_proof_is_not_authority')
            # Production cannot launder nested synthetic original-intent evidence.
            def synthetic(value: Any) -> bool:
                if isinstance(value,dict):return value.get('origin')=='synthetic' or any(synthetic(v) for v in value.values())
                if isinstance(value,list):return any(synthetic(v) for v in value)
                return False
            if synthetic(payload):raise Unavailable('synthetic_authority_evidence')
            return _VerifiedAuthority(json.loads(core.canonical(payload)),self._capability)
        result=self.verifier.verify(self.reader(request),request,issue)
        if not isinstance(result,_VerifiedAuthority) or result.capability is not self._capability:
            raise Unavailable('unverified_private_authority')
        return result.payload
