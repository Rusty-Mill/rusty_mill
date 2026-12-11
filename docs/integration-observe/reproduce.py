"""Reproduce synthetic adapter coverage plus both immutable earlier slice reports."""
import argparse
import json
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[2]
sys.path.insert(0,str(ROOT/'.github/scripts'))
import integration_replay as core
import integration_shadow as shadow
import integration_observe as adapter
import test_integration_observe as cases


def run(args: list[str]) -> bytes:
    return subprocess.run([sys.executable,*args],cwd=ROOT,capture_output=True,check=True).stdout


def reproduce() -> dict:
    with tempfile.TemporaryDirectory() as directory:
        work=Path(directory)
        old=ROOT/'docs/integration-replay'
        run(['.github/scripts/integration_replay_report.py',str(old/'public-evidence.json'),str(work/'phase1')])
        verified=[]
        for path in sorted((old/'results').iterdir()):
            assert path.read_bytes()==(work/'phase1'/path.name).read_bytes(),path.name
            verified.append(str(path.relative_to(ROOT)))
        for name in ['pre-enqueue-replay','synthetic-replay','unequal-bases-replay','collision-replay']:
            run(['.github/scripts/integration_replay.py',str(old/(name+'.json')),'--db',str(work/(name+'.db'))])
        for name in ['baseline','pilot']:
            actual=json.loads(run(['.github/scripts/integration_replay.py',str(old/'results'/(name+'-input.json')),
                                   '--db',str(work/(name+'.db'))]))
            assert actual==json.loads((old/'results'/(name+'-output.json')).read_text())
        for at in [200,201]:
            args=['.github/scripts/integration_shadow.py','--db',str(work/'phase2.db'),'--at',str(at)]
            if at==200:args+=['--input','docs/integration-shadow/observations.json','--labels','docs/integration-shadow/labels.json']
            actual=run(args)
            path=ROOT/f'docs/integration-shadow/at{at}.json'
            assert actual==path.read_bytes(),path.name
            verified.append(str(path.relative_to(ROOT)))
        controls=[('pre_enqueue',cases.fixtures.capture(),200,True),
                  ('queued_finality',cases.fixtures.capture('queued_finality'),200,True),
                  ('newer_base_finality',cases.fixtures.capture('queued_finality',True),200,True)]
        inputs=controls+[(name,data,at,False) for name,data,at in cases.negatives()]
        rows=[]
        for name,data,at,expected in inputs:
            path=work/'input.json';path.write_text(json.dumps(data))
            result=json.loads(run(['.github/scripts/integration_observe.py','--once','--opt-in',
                '--fake-transport',str(path),'--db',str(work/(name+'-adapter.db')),'--at',str(at)]))
            receipt=result['shadow']['current'][0]
            rows.append(dict(case=name,stage=data['config']['stage'],at=at,expected=expected,
                             would_admit=receipt['would_admit'],receipt=receipt['id'],
                             reasons=receipt['reasons'],source_gaps=result['gaps'],
                             source_reads=result['new_reads'],input_hash=core.digest(data)))
        false_admissions=[r['case'] for r in rows if r['would_admit'] and not r['expected']]
        differences=[r['case'] for r in rows if r['would_admit'] != r['expected']]
        assert not differences,differences
        return dict(version=adapter.VERSION,core_version=core.VERSION,shadow_version=shadow.VERSION,
                    fixture_only=True,activation='disabled',controls=len(controls),negative_cases=len(rows)-len(controls),
                    false_admissions=false_admissions,differences=differences,rows=rows,
                    immutable_reports_reproduced=verified,
                    protocol_tests='python3 -m unittest discover -s .github/scripts -p test_integration_observe.py -v',
                    unverified=['deployment authentication/access and GraphQL queue schema',
                                'private issuer/signature and revocation service verification',
                                'no-redirect tested-tree artifact acquisition and attempt provenance',
                                'Board immutable declarations, cross-service consistency and retention',
                                'elapsed observation, independent real labels and operational benefit'])


def main() -> None:
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output',type=Path)
    args=parser.parse_args()
    data=json.dumps(reproduce(),indent=2,sort_keys=True)+'\n'
    if args.output:args.output.write_text(data)
    else:print(data,end='')


if __name__=='__main__':main()
