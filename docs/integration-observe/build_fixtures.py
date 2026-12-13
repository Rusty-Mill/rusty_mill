"""Synthetic named-port captures; no live service data or private receipts."""
import copy
from dataclasses import asdict
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0,str(ROOT/'.github/scripts'))
import integration_observe as adapter
import integration_replay as core


def seal(private: dict) -> None:
    private['fixture_verified_hash']=core.digest({k:v for k,v in private.items() if k!='fixture_verified_hash'})


def capture(stage: str = 'pre_enqueue', newer: bool = False) -> dict:
    base = ROOT/'docs/integration-replay'
    name = 'pre-enqueue-replay.json' if stage=='pre_enqueue' else 'unequal-bases-replay.json' if newer else 'synthetic-replay.json'
    seed=json.loads((base/name).read_text())
    snapshot=copy.deepcopy(seed['events'][1 if newer else 0]['data'])
    identity=snapshot['identity']
    source_head,tested_base=identity['head'],identity['base']
    main=identity['group_base'] if stage=='queued_finality' else tested_base
    config=dict(repository=adapter.shadow.REPO,repository_id=1000,base_ref='main',pr=1,
                stage=stage,card_id='fixture-card-1',app_id=1001,workflow_id=42,
                capture_id='synthetic-'+stage+('-newer' if newer else ''),
                reviewers=['reviewer'],authorizers=['owner'])
    pull=dict(number=1,base_ref='main',head_repository_id=1000,head=source_head,base=main,
              open=True,draft=False,conflicted=False,author='builder')
    main_record=dict(ref='main',sha=main)
    timeline=[dict(id=10,event='commented',at=150)]
    reviews=[dict(id=20,pr=1,repository_id=1000,actor='reviewer',head=source_head,
                  state='APPROVED',submitted_at=100)]
    threads=[]
    dependencies=[dict(pr=901,head='1'*40),dict(pr=902,head='2'*40)]
    card=dict(id=config['card_id'],revision=1,repository=adapter.shadow.REPO,pr=1,declared_head=source_head,
              holds=[],blockers=[],claims=[],dependencies=dependencies,
              holds_complete=True,claims_complete=True,dependencies_complete=True)
    def receipt(reference: str, operation: dict, approved: bool = True) -> dict:
        return dict(issuer='owner',reference=reference,operation=copy.deepcopy(operation),
                    action='finalize' if stage=='queued_finality' else 'enqueue',
                    issued_at=100,expires_at=201,revoked=False,approved=approved)
    private=dict(sequence=1,core_version=core.VERSION,revocations_complete=True,authorization=receipt('synthetic-owner-reference',identity),
                 holds=[],holds_complete=True,review_receipt=None,original_intent=None,base_advance=None,
                 hold_coverage=dict(card_id=card['id'],card_revision=1,timeline=core.digest(timeline),
                                    reviews=core.digest(reviews),threads=core.digest(threads)))
    if stage=='queued_finality':
        original=copy.deepcopy(snapshot['intent_link']['intent'])
        private['original_intent']=dict(snapshot=original,snapshot_hash=core.digest(original),
                                        key=core.snapshot(original).identity.key,decided_at=200,attested_at=200,
                                        expires_at=260,reference='synthetic-original-intent',operation=copy.deepcopy(identity))
        private['base_advance']=receipt('synthetic-base-advance',identity,newer)
        private['base_advance']['action']='advance_base'
    seal(private)
    commits={}
    runs=[]
    for event in ['pull_request']+(['merge_group'] if stage=='queued_finality' else []):
        group=event=='merge_group'
        run_id=10002 if group else 10001
        head=identity['group'] if group else source_head
        expected_base=main if group else tested_base
        commit=head if group else 'e'*40
        tree='9'*40 if group else 'f'*40
        commits[commit]=dict(sha=commit,tree=tree,parents=[expected_base,source_head])
        runs.append(dict(id=run_id,run_id=run_id,attempt=1,repository_id=1000,repository=adapter.shadow.REPO,
                         workflow_id=42,workflow='.github/workflows/ci.yml',app_id=1001,app='github-actions',
                         event=event,head=head,base=expected_base,tested_commit=commit,
                         required_binding_complete=True,jobs_complete=True,
                         tested_tree=dict(run_id=run_id,attempt=1,expired=False,file=adapter.TESTED_RECORD_FILE,
                                          artifact_id=run_id+1,tree=tree,first_parent=expected_base),
                         jobs=[dict(id=run_id+2,run_id=run_id,attempt=1,head=head,name='required-gate',
                                    status='completed',conclusion='success',completed_at=190)]))
    queue=dict(id='synthetic-immutable-queue-incarnation',group=identity['group'],parents=identity['parents'],
               source_head=source_head,pr=1,incarnation_complete=True)
    replies=[]
    def add(operation: str, subject: str, record: dict | None = None, items: list | None = None,
            page: int = 1, next_page: int | None = None, complete: bool = True) -> None:
        host=adapter.HOSTS[operation.split('.')[0]]
        response=dict(host=host,status=200,repository=adapter.shadow.REPO,repository_id=1000,
                      capture_id=config['capture_id'],observed_at=200,complete=complete,next_page=next_page)
        response['record' if record is not None else 'items']=copy.deepcopy(record if record is not None else items)
        replies.append(dict(request=asdict(adapter.Read(operation,host,adapter.shadow.REPO,subject,page)),response=response))
    add('github.repository',adapter.shadow.REPO,dict(id=1000,full_name=adapter.shadow.REPO,default_branch='main'))
    add('github.pull','1',pull);add('github.main','main',main_record);add('board.card',card['id'],card)
    for name,rows in [('timeline',timeline),('reviews',reviews),('threads',threads)]:add('github.'+name,'1',items=rows)
    if stage=='queued_finality':add('github.queue','1',queue)
    add('github.ci','1',items=runs)
    if stage=='queued_finality':add('github.commit',identity['group'],commits[identity['group']])
    for row in runs:add('github.commit',row['tested_commit'],commits[row['tested_commit']])
    dependency_reads=[]
    for i,dep in enumerate(dependencies):
        sha=str(5+i)*40
        merged=dict(pr=dep['pr'],repository_id=1000,merged=True,head=dep['head'],merge_commit=sha,
                    parents=[tested_base,dep['head']])
        add('github.dependency',str(dep['pr']),merged)
        commit_record=dict(sha=sha,tree='3'*40,parents=merged['parents'])
        ancestry=dict(merge=sha,base=main,ancestor=True)
        add('github.commit',sha,commit_record)
        add('github.ancestry',sha+':'+main,ancestry)
        dependency_reads.append((dep,merged,commit_record,ancestry))
    add('owner.verified_receipts','1',private)
    for dep,merged,commit_record,ancestry in dependency_reads:
        add('github.dependency',str(dep['pr']),merged)
        add('github.commit',merged['merge_commit'],commit_record)
        add('github.ancestry',merged['merge_commit']+':'+main,ancestry)
    for name,stream in [('timeline',timeline),('reviews',reviews),('threads',threads),('ci',runs)]:
        add('github.'+name,'1',items=stream)
    add('github.pull','1',pull);add('github.main','main',main_record);add('board.card',card['id'],card)
    add('owner.fence','1',dict(sequence=private['sequence'],hash=core.digest(private)))
    return dict(version=adapter.VERSION,fixture_only=True,config=config,replies=replies)


def build() -> None:
    for name,stage,newer in [('pre_enqueue','pre_enqueue',False),('finality','queued_finality',False),
                             ('newer_base','queued_finality',True)]:
        (Path(__file__).parent/(name+'.json')).write_text(json.dumps(capture(stage,newer),indent=2,sort_keys=True)+'\n')


if __name__=='__main__':build()
