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

VERSION = 1
REPO = 'Rusty-Mill/rusty_mill'


def read_json(path: Path) -> Any:
    """Read a regular local fixture; reject duplicate JSON keys and nonfinite values."""
    def unique(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError('duplicate JSON key')
            result[key] = value
        return result
    def nonfinite(value: str) -> None:
        raise ValueError('nonfinite JSON value')
    if not path.is_file():
        raise ValueError('fixture must be a regular file')
    return json.loads(path.read_text(), object_pairs_hook=unique, parse_constant=nonfinite)


@dataclass(frozen=True)
class Observation:
    id: str
    observed_at: int
    snapshot: core.Snapshot

    @property
    def snapshot_hash(self) -> str:
        return core.digest(asdict(self.snapshot))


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


def load_labels(path: Path | None) -> list[dict[str, Any]]:
    """Independent expected labels, never operational enqueue/merge outcomes."""
    if path is None:
        return []
    raw = read_json(path)
    if set(raw) != {'version','labels'} or raw['version'] != VERSION or not isinstance(raw['labels'],list):
        raise ValueError('invalid label document')
    fields = {'snapshot_hash','at','policy_hash','expected_would_admit','captured_at','labeler','rationale','outcome_seen'}
    for label in raw['labels']:
        if (not isinstance(label,dict) or set(label) != fields
                or type(label['expected_would_admit']) is not bool or label['outcome_seen'] is not False
                or not core.integer(label['at']) or not core.integer(label['captured_at'])
                or label['captured_at'] > label['at']
                or not all(isinstance(label[k],str) and label[k] for k in ['snapshot_hash','policy_hash','labeler','rationale'])):
            raise ValueError('invalid independent label')
    return raw['labels']


class ShadowLedger:
    """Atomic file observations and time-specific receipts; never dispatches an intent."""
    def __init__(self, path: Path, policy: core.Policy | None):
        self.db = sqlite3.connect(path,isolation_level=None)
        tables = {r[0] for r in self.db.execute("SELECT name FROM sqlite_master WHERE type='table'")}
        expected = {'shadow_meta','deliveries','snapshots','latest','quarantine','conflicts','ci_runs','receipts','intents','labels'}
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
                CREATE TABLE deliveries(id TEXT PRIMARY KEY, body TEXT NOT NULL);
                CREATE TABLE snapshots(hash TEXT PRIMARY KEY, body TEXT NOT NULL);
                CREATE TABLE latest(pr INTEGER PRIMARY KEY, revision INTEGER, hash TEXT, observed_at INTEGER);
                CREATE TABLE quarantine(pr INTEGER PRIMARY KEY, reason TEXT NOT NULL);
                CREATE TABLE conflicts(hash TEXT PRIMARY KEY, body TEXT NOT NULL);
                CREATE TABLE ci_runs(run_id INTEGER PRIMARY KEY, binding TEXT NOT NULL);
                CREATE TABLE receipts(id TEXT PRIMARY KEY, body TEXT NOT NULL);
                CREATE TABLE intents(key TEXT PRIMARY KEY, first_receipt TEXT NOT NULL);
                CREATE TABLE labels(snapshot_hash TEXT, at INTEGER, body TEXT NOT NULL, PRIMARY KEY(snapshot_hash,at));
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
        self.db.execute('INSERT OR IGNORE INTO conflicts VALUES (?,?)',(core.digest(body),body))
        for pr in {old_pr,observation.snapshot.identity.pr}:
            self.db.execute('INSERT OR IGNORE INTO quarantine VALUES (?,?)',(pr,'contradictory_observation'))

    def _ingest(self, o: Observation, at: int) -> None:
        if o.observed_at > at:
            raise ValueError('future source observation')
        s = o.snapshot
        body = core.canonical(asdict(o))
        prior = self.db.execute('SELECT body FROM deliveries WHERE id=?',(o.id,)).fetchone()
        self.db.execute('INSERT OR IGNORE INTO snapshots VALUES (?,?)',(o.snapshot_hash,core.canonical(asdict(s))))
        # Retain authenticated immutable bindings even for late source delivery.
        for c in core.verified_checks(s,self.policy,o.observed_at):
            binding = core.canonical(c.run_binding)
            old = self.db.execute('SELECT binding FROM ci_runs WHERE run_id=?',(c.run_id,)).fetchone()
            if old and old[0] != binding:
                binding = '[]'
            self.db.execute('INSERT OR REPLACE INTO ci_runs VALUES (?,?)',(c.run_id,binding))
        if prior:
            if prior[0] != body:
                old = json.loads(prior[0])
                self._conflict(o,old['snapshot']['identity']['pr'],'delivery_id_reused')
                self.db.execute('INSERT OR IGNORE INTO latest VALUES (?,?,?,?)',
                                (s.identity.pr,s.revision,o.snapshot_hash,o.observed_at))
            return
        self.db.execute('INSERT INTO deliveries VALUES (?,?)',(o.id,body))
        previous = self.db.execute('SELECT revision,hash,observed_at FROM latest WHERE pr=?',(s.identity.pr,)).fetchone()
        if previous and s.revision <= previous[0]:
            if s.revision == previous[0] and o.snapshot_hash != previous[1]:
                self._conflict(o,s.identity.pr,'revision_reused')
            return  # Duplicate or late facts cannot refresh evidence/expiry.
        if previous and o.observed_at < previous[2]:
            self._conflict(o,s.identity.pr,'revision_time_contradiction')
            return
        self.db.execute('INSERT OR REPLACE INTO latest VALUES (?,?,?,?)',(s.identity.pr,s.revision,o.snapshot_hash,o.observed_at))

    def _label(self, label: dict[str, Any], at: int) -> None:
        if label['policy_hash'] != self.policy_hash or label['captured_at'] > at:
            raise ValueError('label policy/time mismatch')
        if not self.db.execute('SELECT 1 FROM snapshots WHERE hash=?',(label['snapshot_hash'],)).fetchone():
            raise ValueError('label references unknown snapshot')
        old = self.db.execute('SELECT body FROM labels WHERE snapshot_hash=? AND at=?',(label['snapshot_hash'],label['at'])).fetchone()
        body = core.canonical(label)
        if old and old[0] != body:
            raise ValueError('conflicting immutable label')
        self.db.execute('INSERT OR IGNORE INTO labels VALUES (?,?,?)',(label['snapshot_hash'],label['at'],body))

    def _evaluate(self, at: int) -> list[dict[str, Any]]:
        runs = {run:tuple(json.loads(binding)) for run,binding in self.db.execute('SELECT run_id,binding FROM ci_runs')}
        current = []
        for pr,hash_value in self.db.execute('SELECT pr,hash FROM latest ORDER BY pr').fetchall():
            raw = json.loads(self.db.execute('SELECT body FROM snapshots WHERE hash=?',(hash_value,)).fetchone()[0])
            s = core.snapshot(raw)
            decision = core.evaluate(s,self.policy,at,runs)
            integrity = [r[0] for r in self.db.execute('SELECT reason FROM quarantine WHERE pr=?',(pr,))]
            relevant = {str(c.run_id):runs.get(c.run_id) for c in core.verified_checks(s,self.policy,at)}
            body = dict(version=VERSION,core_version=core.VERSION,repo=REPO,pr=pr,stage=s.identity.stage,
                        snapshot_hash=hash_value,policy_hash=self.policy_hash,evaluated_at=at,
                        intent_key=s.identity.key,pre_enqueue_key=s.identity.pre_enqueue_key,
                        would_admit=decision.eligible and not integrity,reasons=list(decision.reasons),
                        integrity_holds=integrity,run_context=relevant,fixture_only=True,
                        would_enqueue=bool(decision.eligible and not integrity and s.identity.stage=='pre_enqueue'),
                        would_finalize=bool(decision.eligible and not integrity and s.identity.stage=='queued_finality'))
            receipt_id = core.digest(body)
            self.db.execute('INSERT OR IGNORE INTO receipts VALUES (?,?)',(receipt_id,core.canonical(body)))
            if body['would_admit']:
                self.db.execute('INSERT OR IGNORE INTO intents VALUES (?,?)',(s.identity.key,receipt_id))
            current.append(dict(id=receipt_id,**body))
        return current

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
            for label in labels:
                self._label(label,at)
            current = self._evaluate(at)  # Also runs after restart with no new event.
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
        comparisons = []
        for receipt in current:
            label = self.db.execute('SELECT body FROM labels WHERE snapshot_hash=? AND at=?',(receipt['snapshot_hash'],at)).fetchone()
            if label:
                expected = json.loads(label[0])['expected_would_admit']
                comparisons.append(dict(receipt=receipt['id'],snapshot_hash=receipt['snapshot_hash'],
                                        expected=expected,actual=receipt['would_admit'],match=expected==receipt['would_admit']))
        counts = {table:self.db.execute(f'SELECT count(*) FROM {table}').fetchone()[0]
                  for table in ['deliveries','conflicts','receipts','intents','labels']}
        return dict(fixture_only=True,evaluated_at=at,current=current,counts=counts,comparisons=comparisons,
                    labeled_distinct_snapshots=len({c['snapshot_hash'] for c in comparisons}),
                    unlabeled=len(current)-len(comparisons),differences=[c for c in comparisons if not c['match']],
                    false_admissions=sum(c['actual'] and not c['expected'] for c in comparisons))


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
