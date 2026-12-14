"""P0 synthetic receipt contracts through existing offline entry points only."""
import copy
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import integration_replay as core
import test_integration_observe as existing

ROOT=Path(__file__).resolve().parents[2]
HOME=ROOT/'docs/integration-observe/p0'


def fixture(row: dict) -> dict:
    data=existing.fixtures.capture('queued_finality',row['seed']=='newer')
    private=existing.record(data,'owner.verified_receipts')
    for path,value in row['edits']:
        target=private
        parts=path.split('.')
        for part in parts[:-1]:target=target[part]
        target[parts[-1]]=value
    if row['seed']=='parents':existing.record(data,'github.queue')['parents'].reverse()
    if row['seed']=='owner-aba':existing.record(data,'owner.fence')['sequence']=3
    if row['seed']=='board-aba':existing.record(data,'board.card',1)['revision']=3
    # Same helper and fixture proof as prior synthetic corpus; never production authority.
    if row['seed']!='owner-aba':existing.reseal(data)
    return data


class QueueContracts(unittest.TestCase):
    def test_matrix_existing_adapter_cli(self) -> None:
        report=[]
        with tempfile.TemporaryDirectory() as temp:
            for row in json.loads((HOME/'cases.json').read_text())['cases']:
                data=fixture(row);path=Path(temp)/'input.json';path.write_text(json.dumps(data))
                proc=subprocess.run([sys.executable,str(ROOT/'.github/scripts/integration_observe.py'),
                    '--once','--opt-in','--fake-transport',str(path),'--db',str(Path(temp)/(row['name']+'.db')),
                    '--at','200'],capture_output=True,text=True,check=True)
                result=json.loads(proc.stdout);decision=result['shadow']['current'][0]
                self.assertEqual(decision['would_admit'],row['expected'],row['name'])
                report.append(dict(case=row['name'],input_hash=core.digest(data),expected=row['expected'],
                    would_admit=decision['would_admit'],receipt=decision['id'],reasons=decision['reasons'],gaps=result['gaps']))
        self.assertEqual(report,json.loads((HOME/'results.json').read_text()))

    def test_pending_restart_lost_reply_and_prospective_discovery(self) -> None:
        doc=json.loads((ROOT/'docs/integration-replay/pre-enqueue-replay.json').read_text())
        snapshot=doc['events'][0]
        receipt=dict(id='synthetic-lost-reply',kind='receipt',data=dict(identity=snapshot['data']['identity'],outcome='unknown'))
        doc['events']=[snapshot]
        with tempfile.TemporaryDirectory() as temp:
            path=Path(temp)/'input.json';db=Path(temp)/'ledger.db'
            def run() -> dict:
                path.write_text(json.dumps(doc))
                proc=subprocess.run([sys.executable,str(ROOT/'.github/scripts/integration_replay.py'),str(path),'--db',str(db)],capture_output=True,text=True,check=True)
                return json.loads(proc.stdout)
            pending=run();restart=run()
            self.assertEqual(pending,restart)
            self.assertEqual(pending['operations'][0]['state'],'pending')
            doc['events'].append(receipt)
            before=run();again=run()
            self.assertEqual(before,again)
            self.assertEqual(len(before['operations']),1)
            self.assertEqual(before['operations'][0]['state'],'unknown')
            self.assertFalse(before['operations'][0]['simulated_actionable'])
            discovered=copy.deepcopy(receipt);discovered['id']='synthetic-later-exact-discovery';discovered['data']['outcome']='acknowledged'
            doc['events'].append(discovered)
            after=run()
            self.assertEqual(before['results'],after['results'][:-1])
            self.assertEqual(len(after['operations']),1)
            self.assertEqual(after['operations'][0]['state'],'acknowledged')
            conflict=copy.deepcopy(discovered);conflict['data']['outcome']='failed'
            doc['events'].append(conflict);path.write_text(json.dumps(doc))
            proc=subprocess.run([sys.executable,str(ROOT/'.github/scripts/integration_replay.py'),str(path),'--db',str(db)],capture_output=True,text=True)
            self.assertEqual(proc.returncode,2)


if __name__=='__main__':unittest.main()
