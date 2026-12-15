"""Fixture-only Phase 2 shadow boundary. No service client, credentials or actuator.

Phase 1 owns eligibility and CI provenance. This module records normalized file
observations and immutable time-specific shadow receipts in a separate database.
"""
from __future__ import annotations

import argparse
from dataclasses import asdict, dataclass
import json
import os
from pathlib import Path
import sqlite3
from typing import Any, Protocol

import integration_replay as core

VERSION = 3
REPO = 'Rusty-Mill/rusty_mill'


def decode_json(data: str | bytes) -> Any:
    """Decode captured JSON, rejecting duplicate keys and nonfinite values."""
    def unique(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError('duplicate JSON key')
            result[key] = value
        return result
    def nonfinite(value: str) -> None:
        raise ValueError('nonfinite JSON value')
    return json.loads(data, object_pairs_hook=unique, parse_constant=nonfinite)


def read_json(path: Path) -> Any:
    """Read a regular local fixture; reject duplicate JSON keys and nonfinite values."""
    if not path.is_file():
        raise ValueError('fixture must be a regular file')
    return decode_json(path.read_text())


@dataclass(frozen=True)
class Observation:
    id: str
    observed_at: int
    snapshot: core.Snapshot

    @property
    def snapshot_hash(self) -> str:
        return core.digest(asdict(self.snapshot))

    @property
    def observation_hash(self) -> str:
        return core.digest(asdict(self))


def normalize(raw: Any) -> Observation:
    """Keep all scoped facts explicit; Phase 1 parses their typed structures."""
    row = core.record(Observation, raw)
    s = core.snapshot(row.snapshot)
    if (not isinstance(row.id, str) or not row.id or not core.integer(row.observed_at)
            or s.identity.repo != REPO or not core.integer(s.identity.pr) or s.identity.pr < 1
            or not core.integer(s.revision) or s.revision < 1):
        raise ValueError('invalid fixture observation identity/time/revision')
    # A source cannot claim to have observed evidence from its own future.
    def check_time(value: Any) -> None:
        if isinstance(value, dict):
            if 'origin' in value and 'scope' in value:
                if not core.integer(value['observed_at']) or value['observed_at'] > row.observed_at:
                    raise ValueError('future or unknown evidence observation time')
            for child in value.values():
                check_time(child)
        elif isinstance(value, list):
            for child in value:
                check_time(child)
    check_time(asdict(s))
    return Observation(row.id, row.observed_at, s)


class ObservationSource(Protocol):
    """Read-only port; this slice implements only local fixture input."""
    def read(self) -> tuple[core.Policy, list[Observation]]: ...


@dataclass(frozen=True)
class FixtureSource:
    path: Path

    def read(self) -> tuple[core.Policy, list[Observation]]:
        raw = read_json(self.path)
        if set(raw) != {'version','policy','observations'} or raw['version'] != VERSION:
            raise ValueError('invalid shadow fixture document')
        policy = core.record(core.Policy, raw['policy'])
        if (policy.repo != REPO or type(policy.synthetic) is not bool
                or not isinstance(policy.reviewers,list) or not isinstance(policy.authorizers,list)
                or not all(isinstance(a,str) and a for a in policy.reviewers + policy.authorizers)
                or not isinstance(raw['observations'],list)):
            raise ValueError('invalid shadow fixture policy/observations')
        return policy, [normalize(row) for row in raw['observations']]


def freeze_context(s: core.Snapshot, policy: core.Policy, at: int,
                   runs: dict[int, tuple], holds: list[str]) -> dict[str, Any]:
    """Freeze durable evidence used by the canonical evaluator before labeling.

    Original intent consults bindings at its original decision time even when
    another original gate fails. Unverified references and unrelated PR runs
    contribute no authority or counting differences.
    """
    checks = core.verified_checks(s,policy,at)
    if core.intent_link_bound(s,policy,at):
        checks += core.verified_checks(s.intent_link.intent,policy,s.intent_link.decided_at)
    referenced = {c.run_id for c in checks}
    return dict(run_bindings={str(run):list(runs[run]) if run in runs else None
                              for run in sorted(referenced)}, integrity_holds=sorted(holds))


def material_snapshot(s: core.Snapshot, policy: core.Policy, at: int) -> dict[str, Any]:
    """Strip polling metadata; retain evidence facts and their effective currency.

    This is a counting projection, never an admission evaluator. Original intent
    evidence keeps its original evaluation time, as in the canonical evaluator.
    """
    def project(value: Any) -> Any:
        if isinstance(value, dict):
            if 'origin' in value and 'scope' in value:
                e = core.evidence(value)
                return {**{k:v for k,v in value.items() if k not in {'observed_at','expires_at'}},
                        'current':core.integer(at) and e.current(s.identity,at,policy.synthetic)}
            return {k:project(v) for k,v in value.items()}
        if isinstance(value,list):
            return [project(v) for v in value]
        return value
    raw = asdict(s)
    raw.pop('revision')
    raw.pop('intent_link')
    result = project(raw)
    # Only these snapshot collections are order-independent. Preserve multiplicity,
    # every exact input hash, and ordered identity/evidence-scope parents.
    for name in ('holds','blockers','dependencies','checks'):
        if isinstance(result[name],list):
            result[name] = sorted(result[name],key=core.canonical)
    if s.intent_link:
        link = asdict(s.intent_link)
        link.pop('intent')
        link.pop('decided_at')
        result['intent_link'] = project(link)
        result['intent_link']['intent'] = material_snapshot(s.intent_link.intent,policy,s.intent_link.decided_at)
    else:
        result['intent_link'] = None
    return result


def load_labels(path: Path | None) -> list[dict[str, Any]]:
    """Independent expected labels, never operational enqueue/merge outcomes."""
    if path is None:
        return []
    raw = read_json(path)
    if set(raw) != {'version','labels'} or raw['version'] != VERSION or not isinstance(raw['labels'],list):
        raise ValueError('invalid label document')
    fields = {'snapshot_hash','observation_hash','at','core_version','policy_hash',
              'expected_would_admit','captured_at','labeler','rationale','outcome_seen','evidence_context'}
    for label in raw['labels']:
        if (not isinstance(label,dict) or set(label) != fields
                or not isinstance(label['evidence_context'],dict)
                or set(label['evidence_context']) != {'run_bindings','integrity_holds'}
                or not isinstance(label['evidence_context']['run_bindings'],dict)
                or not isinstance(label['evidence_context']['integrity_holds'],list)
                or type(label['expected_would_admit']) is not bool or label['outcome_seen'] is not False
                or not core.integer(label['at']) or not core.integer(label['captured_at'])
                or not core.integer(label['core_version'])
                or label['captured_at'] > label['at']
                or not all(isinstance(label[k],str) and label[k] for k in
                           ['snapshot_hash','observation_hash','policy_hash','labeler','rationale'])):
            raise ValueError('invalid independent label')
    return raw['labels']


class ShadowLedger:
    """Atomic file observations and time-specific receipts; never dispatches an intent."""
    def __init__(self, path: Path, policy: core.Policy | None) -> None:
        self.db = sqlite3.connect(path,isolation_level=None)
        tables = {r[0] for r in self.db.execute("SELECT name FROM sqlite_master WHERE type='table'")}
        expected = {'shadow_meta','deliveries','snapshots','latest','quarantine','conflicts','ci_runs','receipts','intents','labels','revision_bindings','labeled_cases','comparisons','context_mismatches'}
        if tables and tables != expected:
            self.db.close()
            raise ValueError('refusing non-shadow database (including Phase 1 ledgers)')
        if tables:
            metadata = json.loads(self.db.execute('SELECT body FROM shadow_meta').fetchone()[0])
            if metadata['version'] != VERSION or metadata['core_version'] != core.VERSION:
                raise ValueError('shadow/core version mismatch')
            saved = core.record(core.Policy,metadata['policy'])
            if policy is not None and policy != saved:
                raise ValueError('shadow policy mismatch')
            self.policy = saved
        else:
            if policy is None:
                self.db.close()
                raise ValueError('new shadow database requires fixture input')
            self.policy = policy
            self.db.executescript('''
                BEGIN IMMEDIATE;
                CREATE TABLE shadow_meta(body TEXT NOT NULL);
                CREATE TABLE deliveries(id TEXT PRIMARY KEY, hash TEXT NOT NULL, body TEXT NOT NULL);
                CREATE TABLE snapshots(hash TEXT PRIMARY KEY, body TEXT NOT NULL);
                CREATE TABLE revision_bindings(pr INTEGER, revision INTEGER, hash TEXT NOT NULL, PRIMARY KEY(pr,revision));
                CREATE TABLE comparisons(receipt_id TEXT PRIMARY KEY, body TEXT NOT NULL);
                CREATE TABLE context_mismatches(id TEXT PRIMARY KEY, body TEXT NOT NULL);
                CREATE TABLE labeled_cases(key TEXT PRIMARY KEY, first_receipt TEXT NOT NULL);
                CREATE TABLE latest(pr INTEGER PRIMARY KEY, revision INTEGER, hash TEXT, observed_at INTEGER, delivery_id TEXT NOT NULL);
                CREATE TABLE quarantine(pr INTEGER PRIMARY KEY, reason TEXT NOT NULL);
                CREATE TABLE conflicts(hash TEXT PRIMARY KEY, observation_hash TEXT NOT NULL, body TEXT NOT NULL);
                CREATE INDEX conflicts_by_observation ON conflicts(observation_hash);
                CREATE TABLE ci_runs(run_id INTEGER PRIMARY KEY, binding TEXT NOT NULL);
                CREATE TABLE receipts(id TEXT PRIMARY KEY, body TEXT NOT NULL);
                CREATE TABLE intents(key TEXT PRIMARY KEY, first_receipt TEXT NOT NULL);
                CREATE TABLE labels(observation_hash TEXT, at INTEGER, context_hash TEXT, body TEXT NOT NULL, PRIMARY KEY(observation_hash,at,context_hash));
                CREATE TRIGGER immutable_delivery_update BEFORE UPDATE ON deliveries BEGIN SELECT RAISE(ABORT,'immutable delivery'); END;
                CREATE TRIGGER immutable_delivery_delete BEFORE DELETE ON deliveries BEGIN SELECT RAISE(ABORT,'immutable delivery'); END;
                CREATE TRIGGER immutable_snapshot_update BEFORE UPDATE ON snapshots BEGIN SELECT RAISE(ABORT,'immutable snapshot'); END;
                CREATE TRIGGER immutable_snapshot_delete BEFORE DELETE ON snapshots BEGIN SELECT RAISE(ABORT,'immutable snapshot'); END;
                CREATE TRIGGER immutable_revision_update BEFORE UPDATE ON revision_bindings BEGIN SELECT RAISE(ABORT,'immutable revision binding'); END;
                CREATE TRIGGER immutable_revision_delete BEFORE DELETE ON revision_bindings BEGIN SELECT RAISE(ABORT,'immutable revision binding'); END;
                CREATE TRIGGER immutable_comparison_update BEFORE UPDATE ON comparisons BEGIN SELECT RAISE(ABORT,'immutable comparison'); END;
                CREATE TRIGGER immutable_comparison_delete BEFORE DELETE ON comparisons BEGIN SELECT RAISE(ABORT,'immutable comparison'); END;
                CREATE TRIGGER immutable_mismatch_update BEFORE UPDATE ON context_mismatches BEGIN SELECT RAISE(ABORT,'immutable mismatch'); END;
                CREATE TRIGGER immutable_mismatch_delete BEFORE DELETE ON context_mismatches BEGIN SELECT RAISE(ABORT,'immutable mismatch'); END;
                CREATE TRIGGER immutable_receipt_update BEFORE UPDATE ON receipts BEGIN SELECT RAISE(ABORT,'immutable receipt'); END;
                CREATE TRIGGER immutable_receipt_delete BEFORE DELETE ON receipts BEGIN SELECT RAISE(ABORT,'immutable receipt'); END;
                CREATE TRIGGER immutable_label_update BEFORE UPDATE ON labels BEGIN SELECT RAISE(ABORT,'immutable label'); END;
                CREATE TRIGGER immutable_label_delete BEFORE DELETE ON labels BEGIN SELECT RAISE(ABORT,'immutable label'); END;
            ''')
            self.db.execute('INSERT INTO shadow_meta VALUES (?)',(core.canonical(dict(version=VERSION,core_version=core.VERSION,policy=asdict(policy),last_at=-1)),))
            self.db.execute('COMMIT')
        self.policy_hash = core.digest(asdict(self.policy))

    def _conflict(self, observation: Observation, old_pr: int, cause: str) -> None:
        body = core.canonical(dict(observation=asdict(observation),old_pr=old_pr,cause=cause))
        self.db.execute('INSERT OR IGNORE INTO conflicts VALUES (?,?,?)',
                        (core.digest(body),observation.observation_hash,body))
        for pr in {old_pr,observation.snapshot.identity.pr}:
            self.db.execute('INSERT OR IGNORE INTO quarantine VALUES (?,?)',(pr,'contradictory_observation'))

    def _ingest(self, o: Observation, at: int) -> None:
        if o.observed_at > at:
            raise ValueError('future source observation')
        s = o.snapshot
        pr = s.identity.pr
        snapshot_hash = o.snapshot_hash
        observation_hash = o.observation_hash
        body = core.canonical(asdict(o))
        prior = self.db.execute('SELECT body FROM deliveries WHERE id=?',(o.id,)).fetchone()
        if prior and prior[0] == body:
            return
        if self.db.execute('SELECT 1 FROM conflicts WHERE observation_hash=?',(observation_hash,)).fetchone():
            return  # A replay of rejected evidence has already quarantined the affected PRs.
        bound = self.db.execute('SELECT hash FROM revision_bindings WHERE pr=? AND revision=?',
                                (pr,s.revision)).fetchone()
        revision_conflict = bound is not None and bound[0] != snapshot_hash
        if revision_conflict:
            self._conflict(o,pr,'revision_reused')
        if prior:
            self._conflict(o,json.loads(prior[0])['snapshot']['identity']['pr'],'delivery_id_reused')
        if prior or revision_conflict:
            return
        previous = self.db.execute('SELECT revision,observed_at FROM latest WHERE pr=?',(pr,)).fetchone()
        advances = previous is None or s.revision > previous[0]
        if advances and previous and o.observed_at < previous[1]:
            self._conflict(o,pr,'revision_time_contradiction')
            return
        self.db.execute('INSERT INTO deliveries VALUES (?,?,?)',(o.id,observation_hash,body))
        self.db.execute('INSERT OR IGNORE INTO snapshots VALUES (?,?)',(snapshot_hash,core.canonical(asdict(s))))
        self.db.execute('INSERT OR IGNORE INTO revision_bindings VALUES (?,?,?)',(pr,s.revision,snapshot_hash))
        # Retain authenticated immutable bindings even for late source delivery.
        for c in core.verified_checks(s,self.policy,o.observed_at):
            binding = core.canonical(c.run_binding)
            old = self.db.execute('SELECT binding FROM ci_runs WHERE run_id=?',(c.run_id,)).fetchone()
            if old and old[0] != binding:
                binding = '[]'
            self.db.execute('INSERT OR REPLACE INTO ci_runs VALUES (?,?)',(c.run_id,binding))
        if advances:
            self.db.execute('INSERT OR REPLACE INTO latest VALUES (?,?,?,?,?)',
                            (pr,s.revision,snapshot_hash,o.observed_at,o.id))

    def _label(self, label: dict[str, Any], current: dict[str, dict[str, Any]], at: int) -> None:
        if (label['policy_hash'] != self.policy_hash or label['core_version'] != core.VERSION
                or label['at'] != at or label['captured_at'] > at):
            raise ValueError('label policy, evaluator version or time mismatch')
        receipt = current.get(label['observation_hash'])
        if receipt is None or receipt['snapshot_hash'] != label['snapshot_hash']:
            raise ValueError('label references stale or mismatched snapshot/observation')
        if label['captured_at'] < receipt['observed_at']:
            raise ValueError('label predates its source observation')
        context_hash = core.digest(label['evidence_context'])
        key = (label['observation_hash'],at,context_hash)
        old = self.db.execute('SELECT body FROM labels WHERE observation_hash=? AND at=? AND context_hash=?',key).fetchone()
        body = core.canonical(label)
        if old and old[0] != body:
            raise ValueError('conflicting immutable label')
        if old:
            return  # A replayed label can be audited, even if its context has since changed.
        if context_hash != receipt['context_hash']:
            raise ValueError('label references mismatched evidence context')
        self.db.execute('INSERT INTO labels VALUES (?,?,?,?)',(*key,body))

    def _evaluate(self, at: int) -> list[dict[str, Any]]:
        runs = {run:tuple(json.loads(binding)) for run,binding in self.db.execute('SELECT run_id,binding FROM ci_runs')}
        current = []
        projections = self.db.execute('''SELECT pr,latest.hash,delivery_id,observed_at,deliveries.hash
                                         FROM latest JOIN deliveries ON delivery_id=id ORDER BY pr''')
        for pr,hash_value,delivery_id,observed_at,observation_hash in projections.fetchall():
            raw = json.loads(self.db.execute('SELECT body FROM snapshots WHERE hash=?',(hash_value,)).fetchone()[0])
            s = core.snapshot(raw)
            integrity = [r[0] for r in self.db.execute('SELECT reason FROM quarantine WHERE pr=?',(pr,))]
            context = freeze_context(s,self.policy,at,runs,integrity)
            decision = core.evaluate(s,self.policy,at,runs)
            case_key = core.digest(dict(policy_hash=self.policy_hash,
                                       snapshot=material_snapshot(s,self.policy,at),
                                       evidence_context=context,decision=asdict(decision)))
            body = dict(version=VERSION,core_version=core.VERSION,repo=REPO,pr=pr,stage=s.identity.stage,
                        snapshot_hash=hash_value,policy_hash=self.policy_hash,evaluated_at=at,
                        observation_hash=observation_hash,delivery_id=delivery_id,observed_at=observed_at,
                        intent_key=s.identity.key,pre_enqueue_key=s.identity.pre_enqueue_key,
                        would_admit=decision.eligible and not integrity,reasons=list(decision.reasons),
                        integrity_holds=integrity,evidence_context=context,context_hash=core.digest(context),
                        case_key=case_key,fixture_only=True,
                        would_enqueue=bool(decision.eligible and not integrity and s.identity.stage=='pre_enqueue'),
                        would_finalize=bool(decision.eligible and not integrity and s.identity.stage=='queued_finality'))
            receipt_id = core.digest(body)
            self.db.execute('INSERT OR IGNORE INTO receipts VALUES (?,?)',(receipt_id,core.canonical(body)))
            if body['would_admit']:
                self.db.execute('INSERT OR IGNORE INTO intents VALUES (?,?)',(s.identity.key,receipt_id))
            current.append(dict(id=receipt_id,**body))
        return current

    def _compare(self, current: list[dict[str, Any]], at: int) -> tuple[list[dict], list[dict]]:
        comparisons, mismatches = [], []
        for receipt in current:
            rows = self.db.execute('SELECT context_hash,body FROM labels WHERE observation_hash=? AND at=?',
                                   (receipt['observation_hash'],at)).fetchall()
            matching = [body for context_hash,body in rows if context_hash == receipt['context_hash']]
            if not matching:
                if rows:
                    mismatches.append(dict(receipt=receipt['id'],snapshot_hash=receipt['snapshot_hash'],at=at,
                                           observation_hash=receipt['observation_hash'],
                                           actual_context_hash=receipt['context_hash'],
                                           label_context_hashes=sorted(h for h,_ in rows)))
                continue  # A label for different effective evidence is not a comparison.
            label = json.loads(matching[0])
            expected = label['expected_would_admit']
            comparisons.append(dict(receipt=receipt['id'],snapshot_hash=receipt['snapshot_hash'],at=at,
                                    observation_hash=receipt['observation_hash'],label_hash=core.digest(label),
                                    context_hash=receipt['context_hash'],case_key=receipt['case_key'],
                                    expected=expected,actual=receipt['would_admit'],match=expected==receipt['would_admit']))
            self.db.execute('INSERT OR IGNORE INTO labeled_cases VALUES (?,?)',
                            (receipt['case_key'],receipt['id']))
        for comparison in comparisons:
            self.db.execute('INSERT OR IGNORE INTO comparisons VALUES (?,?)',
                            (comparison['receipt'],core.canonical(comparison)))
        for mismatch in mismatches:
            self.db.execute('INSERT OR IGNORE INTO context_mismatches VALUES (?,?)',
                            (core.digest(mismatch),core.canonical(mismatch)))
        return comparisons, mismatches

    def _report(self, current: list[dict], comparisons: list[dict],
                mismatches: list[dict], at: int) -> dict[str, Any]:
        """Read current and cumulative figures within the same frozen transaction."""
        counts = {table:self.db.execute(f'SELECT count(*) FROM {table}').fetchone()[0]
                  for table in ['deliveries','conflicts','receipts','intents','labels','revision_bindings','labeled_cases','comparisons','context_mismatches']}
        audit = [json.loads(body) for body, in self.db.execute('SELECT body FROM comparisons ORDER BY receipt_id')]
        historical_mismatches = [json.loads(body) for body, in self.db.execute('SELECT body FROM context_mismatches ORDER BY id')]
        false_admissions = [c for c in audit if c['actual'] and not c['expected']]
        holds = [dict(pr=pr,reason=reason) for pr,reason in self.db.execute('SELECT pr,reason FROM quarantine ORDER BY pr')]
        return dict(fixture_only=True,evaluated_at=at,current=current,counts=counts,quarantined_prs=holds,
                    current_comparisons=comparisons,current_labeled_snapshots=len(comparisons),
                    current_labeled_cases=len({c['case_key'] for c in comparisons}),
                    current_label_context_mismatches=mismatches,current_unlabeled=len(current)-len(comparisons),
                    current_differences=[c for c in comparisons if not c['match']],
                    current_false_admissions=sum(c['actual'] and not c['expected'] for c in comparisons),
                    cumulative_labeled_cases=counts['labeled_cases'],cumulative_comparisons=len(audit),
                    cumulative_differences=[c for c in audit if not c['match']],
                    cumulative_false_admissions=len(false_admissions),
                    cumulative_false_admission_cases=len({c['case_key'] for c in false_admissions}),
                    cumulative_label_context_mismatches=historical_mismatches)

    def cycle(self, observations: list[Observation], labels: list[dict[str,Any]], at: int,
              crash: str | None = None) -> dict[str,Any]:
        """Commit input, bindings, labels and re-evaluated immutable receipts together."""
        if not core.integer(at):
            raise ValueError('explicit nonnegative evaluation time required')
        self.db.execute('BEGIN IMMEDIATE')
        try:
            metadata = json.loads(self.db.execute('SELECT body FROM shadow_meta').fetchone()[0])
            if at < metadata['last_at']:
                raise ValueError('evaluation clock rollback')
            for o in observations:
                self._ingest(o,at)
            current = self._evaluate(at)  # Also runs after restart with no new event.
            if labels:
                by_observation = {r['observation_hash']:r for r in current}
                for label in labels:
                    self._label(label,by_observation,at)
            comparisons, mismatches = self._compare(current,at)
            report = self._report(current,comparisons,mismatches,at)
            metadata['last_at'] = at
            self.db.execute('UPDATE shadow_meta SET body=?',(core.canonical(metadata),))
            if crash == 'before_commit':
                os._exit(71)
            self.db.execute('COMMIT')
        except BaseException:
            self.db.execute('ROLLBACK')
            raise
        if crash == 'after_commit':
            os._exit(72)  # Simulated lost acknowledgement; replay the same cycle.
        return report



def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--input',type=Path,help='local fixture file; omit to re-evaluate stored facts')
    parser.add_argument('--labels',type=Path,help='independent fixture labels, never actual outcomes')
    parser.add_argument('--db',type=Path,required=True,help='separate disposable shadow database')
    parser.add_argument('--at',type=int,required=True,help='explicit evaluation time, UTC epoch seconds')
    parser.add_argument('--crash-at',choices=['before_commit','after_commit'],help=argparse.SUPPRESS)
    args = parser.parse_args()
    ledger = None
    try:
        policy, observations = FixtureSource(args.input).read() if args.input else (None,[])
        ledger = ShadowLedger(args.db,policy)
        print(core.canonical(ledger.cycle(observations,load_labels(args.labels),args.at,args.crash_at)))
    except (ValueError,TypeError,KeyError,sqlite3.Error,OSError) as exc:
        parser.exit(2,f'shadow rejected: {exc}\n')
    finally:
        if ledger:
            ledger.db.close()


if __name__ == '__main__':
    main()
