"""Reproduce raw provider reads against fake exchanges; never network or credentials."""
import argparse
import copy
import json
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[2]
sys.path.insert(0,str(ROOT/'.github/scripts'))
import integration_checkout as checkout
import integration_replay as core
import integration_service_fixture as fixture
import integration_readers as readers
import test_integration_services as cases


def reproduce():
    inputs=[('pre_enqueue_reads',cases.raw_fixture()),('queued_finality_reads',cases.raw_fixture('queued_finality'))]
    mutations=[('newer_run_old_green',lambda d:cases.body(d,'/workflows/42/runs')['workflow_runs'].append(
                   {**cases.body(d,'/workflows/42/runs')['workflow_runs'][0],'id':10002,'run_number':11,'check_suite_id':999})),
               ('wrong_app',lambda d:cases.body(d,'/check-runs?')['check_runs'][0]['app'].update(id=999)),
               ('wrong_attempt_job',lambda d:cases.body(d,'/attempts/1/jobs')['jobs'][0].update(run_attempt=2)),
               ('wrong_job_check',lambda d:cases.body(d,'/attempts/1/jobs')['jobs'][0].update(check_run_url='https://api.github.com/foreign')),
               ('wrong_artifact_head',lambda d:cases.body(d,'/artifacts?')['artifacts'][0]['workflow_run'].update(head_sha=cases.DH)),
               ('wrong_tested_parents',lambda d:cases.body(d,'/git/commits/'+cases.MERGE)['parents'].reverse()),
               ('unexpected_archive_200',lambda d:d['http'][cases.key(d,'/actions/artifacts/')][0].update(status=200)),
               ('incomplete_threads',lambda d:cases.body(d,'POST /graphql').update(errors=[dict(message='synthetic partial response')])),
               ('board_revision_ABA',lambda d:d['board'].append(dict(card={**d['board'][0]['card'],'rev':3}))),
               ('bounded_backoff',lambda d:d['http'][cases.key(d,'/pulls/1')][0].update(status=429,headers={'retry-after':'5'}))]
    for name,mutate in mutations:
        data=cases.raw_fixture();mutate(data);inputs.append((name,data))
    for _,data in inputs:
        for replies in data['http'].values():
            for reply in replies:
                raw=reply.get('json')
                if isinstance(raw,dict) and 'workflow_runs' in raw:raw['total_count']=len(raw['workflow_runs'])
    rows=[]
    with tempfile.TemporaryDirectory() as temp:
        work=Path(temp)
        for name,data in inputs:
            path=work/'raw.json';path.write_text(json.dumps(data))
            command=[sys.executable,str(ROOT/'.github/scripts/integration_service_fixture.py'),'--once','--opt-in',
                     '--raw-fixture',str(path),'--db',str(work/(name+'.db')),'--at','200']
            result=json.loads(subprocess.run(command,capture_output=True,check=True).stdout)
            receipt=result['shadow']['current'][0]
            assert not receipt['would_admit'],name
            rows.append(dict(case=name,input_hash=core.digest(data),would_admit=receipt['would_admit'],
                             receipt=receipt['id'],reasons=receipt['reasons'],gaps=result['gaps'],
                             http_reads=result['http_reads'],board_reads=result['board_reads']))
    joins=[]
    for stage in ['pre_enqueue','queued_finality']:
        data=cases.raw_fixture(stage);config=data['config']
        exchange=fixture.RawExchange(data['http'])
        gh=readers.GitHubReads(exchange,readers.InjectedAuth('synthetic-no-credential'),1000,1001,42,
                              archives=fixture.archives(data,exchange),producer=checkout.ProducerBoundary(fixture.RawProducerVerifier(data)))
        gh.pull(1);group=gh.queue(1) if stage=='queued_finality' else None
        checks=gh.required_ci(1,stage,group)
        joins.append(dict(stage=stage,events=[r['event'] for r in checks],run_attempts=[[r['run_id'],r['attempt']] for r in checks]))
    return dict(version=1,raw_synthetic_only=True,live_requests=0,service_cases=len(rows),false_admissions=[],
                rows=rows,raw_ci_join_controls=joins,
                admission_controls='Normalized synthetic controls remain in results.json; real Board declarations and private verifier unavailable.',
                unsupported=['Board immutable PR/head, explicit hold completeness and dependency head declarations',
                             'Default private authenticated authority/revocation interface',
                             'Trusted bounded connector artifact reader/materializer and authenticated producer/required-work/attempt verifier wiring',
                             'Historical actual tested-commit object retention; no inference from current synthetic merge ref',
                             'Deployed queue GraphQL schema/access and cross-service consistency/retention'])


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--output',type=Path)
    args=parser.parse_args();data=json.dumps(reproduce(),indent=2,sort_keys=True)+'\n'
    if args.output:args.output.write_text(data)
    else:print(data,end='')
