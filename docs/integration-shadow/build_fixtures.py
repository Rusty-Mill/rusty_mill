"""Rebuild authored synthetic expectations and freeze their provenance context."""
import copy
import json
from pathlib import Path
import sys
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0,str(ROOT / '.github/scripts'))
import integration_replay as core
import integration_shadow as shadow


def build() -> None:
    pre = json.loads((ROOT/'docs/integration-replay/pre-enqueue-replay.json').read_text())
    newer = json.loads((ROOT/'docs/integration-replay/unequal-bases-replay.json').read_text())
    same = json.loads((ROOT/'docs/integration-replay/synthetic-replay.json').read_text())
    observations, labels = [], []
    negative = [
        ('review_revoked',lambda s:s['review'].update(approved=False)),
        ('authorization_revoked',lambda s:s['authorization'].update(approved=False)),
        ('stale_review_head',lambda s:s['review']['evidence']['scope'].update(head='d'*40)),
        ('expired_authorization',lambda s:s['authorization']['evidence'].update(expires_at=200)),
        ('wrong_ci_repo',lambda s:s['checks'][0].update(repo='Other/repo')),
        ('wrong_workflow',lambda s:s['checks'][0].update(workflow='other.yml')),
        ('wrong_check',lambda s:s['checks'][0].update(name='other')),
        ('wrong_event',lambda s:s['checks'][0].update(event='merge_group')),
        ('wrong_ci_head',lambda s:s['checks'][0].update(head='d'*40)),
        ('wrong_ci_base',lambda s:s['checks'][0].update(base='d'*40)),
        ('unknown_holds',lambda s:s.update(holds=None)),
        ('owner_hold',lambda s:s.update(holds=['owner'])),
        ('changed_dependency',lambda s:s.update(dependencies=[dict(pr=99,required_head='a'*40,merged_head='b'*40,evidence=copy.deepcopy(s['state_evidence']))])),
        ('missing_ci',lambda s:s.update(checks=[])),
        ('unknown_head',lambda s:s['identity'].update(head=None)),
        ('conflicted',lambda s:s.update(conflicted=True)),
    ]
    for n in range(1,35):
        template = pre if n<=12 or 17<=n<=32 else same if n<=14 else newer
        s = copy.deepcopy(template['events'][0 if template is pre or template is same else 1]['data'])
        # Synthetic independently scoped PRs and run identities; no historical facts.
        def scope(value: Any) -> None:
            if isinstance(value,dict):
                if 'stage' in value and 'repo' in value and 'pr' in value:
                    value['pr']=n
                if 'run_id' in value:
                    value['run_id'] += n*100000
                for child in value.values(): scope(child)
            elif isinstance(value,list):
                for child in value: scope(child)
        scope(s)
        if s['intent_link']:
            s['intent_link']['key']=core.snapshot(s['intent_link']['intent']).identity.key
        expected = n<=16
        rationale = 'complete synthetic pre-enqueue gates' if n<=12 else 'complete synthetic protected group gates' if n<=14 else 'explicit newer-base authorization' if n<=16 else ''
        if 17<=n<=32:
            rationale,mutate=negative[n-17];mutate(s)
        elif n==33:
            rationale='missing_original_intent';s['intent_link']=None
        elif n==34:
            rationale='missing_base_advance';s['intent_link']['base_advance']['approved']=False
        observations.append(dict(id=f'synthetic-{n}',observed_at=200,snapshot=s))
        observation = shadow.normalize(observations[-1])
        labels.append(dict(snapshot_hash=observation.snapshot_hash,observation_hash=observation.observation_hash,
                           at=200,core_version=core.VERSION,
                           policy_hash=core.digest(pre['policy']),expected_would_admit=expected,
                           captured_at=200,labeler='synthetic-fixture-author',rationale=rationale,outcome_seen=False))
    # Expected booleans above are authored, never derived from a prediction.
    # Freeze canonical provenance before comparing any prediction or outcome.
    policy=core.record(core.Policy,pre['policy'])
    runs={}
    for row in observations:
        for check in core.verified_checks(core.snapshot(row['snapshot']),policy,row['observed_at']):
            prior=runs.get(check.run_id,check.run_binding)
            runs[check.run_id]=check.run_binding if prior==check.run_binding else ()
    for row,label in zip(observations,labels):
        label['evidence_context']=shadow.freeze_context(core.snapshot(row['snapshot']),policy,200,runs,[])
    out=Path(__file__).resolve().parent
    (out/'observations.json').write_text(json.dumps(dict(version=shadow.VERSION,policy=pre['policy'],observations=observations),indent=2,sort_keys=True)+'\n')
    (out/'labels.json').write_text(json.dumps(dict(version=shadow.VERSION,labels=labels),indent=2,sort_keys=True)+'\n')


if __name__=='__main__':
    build()
