"""Exercise the injected service entry point with raw synthetic provider replies only."""
from __future__ import annotations

import argparse
import base64
from dataclasses import asdict
import json
from pathlib import Path
from typing import Callable

import integration_checkout as checkout
from ci_plan import required_job_keys
import integration_observe as adapter
import integration_replay as core
from integration_readers import ConnectorArtifactArchives, GitHubReads, InjectedAuth, MillBoardReads, Request, Response
from integration_services import observe_services


class RawExchange:
    def __init__(self, responses: dict) -> None:
        self.responses=responses
        self.calls=[]
        self.requests=[]
        self.positions={}

    def __call__(self, request: Request) -> Response:
        # No network path and no normalized fact assertions. Match raw method,
        # host, path and fixed GraphQL operation body; auth is never serialized.
        if request.host!='api.github.com':raise ValueError('fixture_host')
        key=request.method+' '+request.target
        if request.body is not None:key+=' '+json.loads(request.body)['query']
        self.calls.append(key);self.requests.append(request)
        position=self.positions.get(key,0);self.positions[key]=position+1
        replies=self.responses[key]
        reply=replies[min(position,len(replies)-1)]
        body=base64.b64decode(reply['base64'],validate=True) if 'base64' in reply else json.dumps(reply['json']).encode()
        return Response(reply.get('status',200),reply.get('headers',{}),body)


class RawArtifactDownloads:
    """Simulate existing connector's exact 302 handoff, without URL following.

    The ZIP comes from an opaque synthetic materialized-file fixture. Its bytes
    are not represented as a 200 response from the GitHub archive API.
    """
    def __init__(self, exchange: RawExchange, archives: dict) -> None:
        self.exchange,self.archives=exchange,archives

    def download(self, *, repo_full_name: str, artifact_id: int) -> dict:
        if repo_full_name!='Rusty-Mill/rusty_mill':raise ValueError('fixture_artifact_scope')
        response=self.exchange(Request('GET','api.github.com',
            f'/repos/{repo_full_name}/actions/artifacts/{artifact_id}/zip',{}))
        if response.status!=302 or not response.headers.get('location'):
            raise ValueError('fixture_expected_provider_302')
        return dict(artifact_id=artifact_id,file_uri=dict(file_id=str(artifact_id)))

    def materialize(self, reference: dict, *, max_bytes: int, deadline: int | None) -> bytes:
        blob=base64.b64decode(self.archives[reference['file_id']],validate=True)
        if len(blob)>max_bytes:raise ValueError('fixture_artifact_size')
        return blob


def archives(data: dict, exchange: RawExchange, *, clock: Callable[[],int] = lambda:200) -> ConnectorArtifactArchives:
    source=RawArtifactDownloads(exchange,data['archives'])
    return ConnectorArtifactArchives(source.download,source.materialize,clock=clock)


class RawProducerVerifier:
    """Offline exact-archive allowlist, used only by the explicit raw fixture CLI.

    Snapshot expected bindings at construction so test input mutation cannot
    authenticate an archive from a different producer/job/attempt automatically.
    This models a privileged verifier; hashes here are not production proof.
    """
    def __init__(self, data: dict) -> None:
        self.allowed={}
        for artifact,encoded in data['archives'].items():
            blob=base64.b64decode(encoded)
            try:record,_,_=checkout.archive_record(blob)
            except ValueError:continue
            context={k:record[k] for k in checkout.ProducerRequest.__dataclass_fields__
                     if k not in {'artifact_id','archive_digest','producer_job_id','manifest_digest'}}
            request=checkout.producer_request(context,int(artifact),blob,record)
            self.allowed[request]=True

    def verify(self, request: checkout.ProducerRequest, manifest: dict,
               issue: Callable[[checkout.ProducerRequest], object]) -> object:
        if (request not in self.allowed or manifest['required_keys']!=required_job_keys((Path(__file__).parents[1]/'workflows/ci.yml').read_text())):
            raise ValueError('synthetic_unbound_producer')
        return issue(request)


class RawBoard:
    def __init__(self, replies: list[dict]) -> None:self.replies,self.calls=replies,[]
    def __call__(self, operation: str, arguments: dict) -> dict:
        if operation!='card_get' or set(arguments)!={'id','history'} or arguments['history']!='all':
            raise ValueError('fixture_board_write_or_scope')
        index=len(self.calls);self.calls.append((operation,arguments))
        return self.replies[min(index,len(self.replies)-1)]


def once(path: Path, db: Path, at: int, crash: str | None = None) -> dict:
    if path.stat().st_size>16*adapter.MAX_BYTES:raise ValueError('fixture_size')
    data=json.loads(path.read_text())
    if data['fixture_only'] is not True:raise ValueError('fixture_required')
    config=core.record(adapter.Config,data['config']);config.validate()
    exchange=RawExchange(data['http']);board=RawBoard(data['board'])
    # P1A remains fixture-only: no callable or service route can be selected by JSON.
    projections=data.get('board_projections')
    projection_index=[0]
    def project(arguments: dict) -> dict:
        index=projection_index[0];projection_index[0]+=1
        return projections[min(index,len(projections)-1)]
    result=observe_services(config,db,GitHubReads(exchange,InjectedAuth('synthetic-no-credential'),
        config.repository_id,config.app_id,config.workflow_id,archives=archives(data,exchange,clock=lambda:at),
        producer=checkout.ProducerBoundary(RawProducerVerifier(data))),MillBoardReads(board,projection=project if projections is not None else None),clock=lambda:at,
        once=True,opt_in=True,crash=crash)
    result.update(raw_fixture_only=True,http_reads=len(exchange.calls),board_reads=len(board.calls))
    return result


def main() -> None:
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--once',required=True,action='store_true')
    parser.add_argument('--opt-in',required=True,action='store_true')
    parser.add_argument('--raw-fixture',type=Path,required=True)
    parser.add_argument('--db',type=Path,required=True)
    parser.add_argument('--at',type=int,required=True)
    parser.add_argument('--crash-at',choices=['before_commit','after_commit'],help=argparse.SUPPRESS)
    args=parser.parse_args()
    try:print(core.canonical(once(args.raw_fixture,args.db,args.at,args.crash_at)))
    except (ValueError,KeyError,TypeError,OSError) as exc:parser.exit(2,'raw observation rejected: '+str(exc)+'\n')


if __name__=='__main__':main()
