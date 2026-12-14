"""P0 synthetic receipt contracts through existing offline entry points only."""
import copy
import json
from pathlib import Path
import subprocess
import sqlite3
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
    if private['original_intent'] is not None:
        private['original_intent']['snapshot_hash']=core.digest(private['original_intent']['snapshot'])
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

    def test_valid_intent_external_same_head_reentry_and_checkpoint_restore(self) -> None:
        scenario=json.loads((HOME/'lost-ack.json').read_text())
        doc=copy.deepcopy(scenario['document'])
        local=core.record(core.Identity,doc['events'][0]['data']['identity'])
        with tempfile.TemporaryDirectory() as temp:
            path=Path(temp)/'input.json';db=Path(temp)/'current.db'
            checkpoint=Path(temp)/'checkpoint.db';restored=Path(temp)/'restored.db'
            def run(target: Path = db, code: int = 0) -> dict:
                path.write_text(json.dumps(doc))
                proc=subprocess.run([sys.executable,str(ROOT/'.github/scripts/integration_replay.py'),str(path),
                                     '--db',str(target)],capture_output=True,text=True)
                self.assertEqual(proc.returncode,code,proc.stderr)
                return json.loads(proc.stdout) if code==0 else {}
            pending=run()
            self.assertEqual(pending['operations'][0]['state'],'pending')
            # A real consistent SQLite backup predates the lost-reply receipt and external deliveries.
            with sqlite3.connect(db) as source, sqlite3.connect(checkpoint) as destination:
                source.backup(destination)
            with sqlite3.connect(checkpoint) as saved:
                frozen=saved.execute('SELECT id,result FROM inbox ORDER BY id').fetchall()
                original_decision=saved.execute('SELECT decision FROM operations').fetchall()
                self.assertEqual(len(frozen),1)
            doc['events'].append(scenario['lost_reply'])
            unknown=run()
            self.assertTrue(unknown['results'][0]['eligible'])
            self.assertEqual(unknown['operations'][0]['key'],local.key)
            self.assertEqual(unknown['operations'][0]['state'],'unknown')
            self.assertFalse(unknown['operations'][0]['simulated_actionable'])
            for entry in scenario['external_entries']:
                identity=core.record(core.Identity,entry['receipt']['data']['identity'])
                self.assertEqual(identity.head,local.head)
                self.assertNotEqual(identity.key,local.key)
                doc['events'].append(entry['receipt'])
                output=run()
                self.assertEqual(output['results'][-1]['status'],'unmatched_receipt')
                self.assertEqual(output['operations'],unknown['operations'])
                self.assertEqual(output['results'][:2],unknown['results'])
                self.assertEqual(output,run())
            # Restore the older backup to a different file, not the current DB.
            with sqlite3.connect(checkpoint) as source, sqlite3.connect(restored) as destination:
                source.backup(destination)
            with sqlite3.connect(restored) as saved:
                self.assertEqual(saved.execute('SELECT count(*) FROM inbox').fetchone()[0],1)
            recovered=run(restored)
            self.assertEqual(recovered,output)
            with sqlite3.connect(restored) as saved:
                for event_id,result in frozen:
                    self.assertEqual(saved.execute('SELECT result FROM inbox WHERE id=?',(event_id,)).fetchone()[0],result)
                self.assertEqual(saved.execute('SELECT decision FROM operations').fetchall(),original_decision)
                self.assertEqual(saved.execute('SELECT state FROM receipts WHERE key=?',(local.key,)).fetchone(),('unknown',))
                self.assertEqual(saved.execute('SELECT count(*) FROM operations').fetchone()[0],1)
            # Exact later discovery is prospective, not inferred from external entries.
            discovered=copy.deepcopy(scenario['lost_reply']);discovered['id']='synthetic-later-exact-discovery'
            discovered['data']['outcome']='acknowledged';doc['events'].append(discovered)
            after=run(restored)
            self.assertEqual(recovered['results'],after['results'][:-1])
            self.assertEqual(len(after['operations']),1)
            self.assertFalse(after['operations'][0]['simulated_actionable'])
            conflict=copy.deepcopy(discovered);conflict['data']['outcome']='failed';doc['events'].append(conflict)
            run(restored,2)


if __name__=='__main__':unittest.main()
