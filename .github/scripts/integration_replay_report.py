"""Build reproducible window replays and discrepancy CSVs from sanitized public facts.

This file has no collection adapter. Reproduction uses the committed normalized
facts; updating them requires a separate authorized read-only evidence collection.
"""
from __future__ import annotations

import argparse
from collections import Counter
import csv
from datetime import datetime
import json
from pathlib import Path
import tempfile
from typing import Any

from integration_replay import VERSION, replay


def timestamp(value: str) -> int:
    return int(datetime.fromisoformat(value.replace('Z', '+00:00')).timestamp())


def write_json(path: Path, value: Any) -> None:
    path.write_text(json.dumps(value, sort_keys=True, indent=2) + '\n')


def report(evidence: dict[str, Any], destination: Path) -> dict[str, Any]:
    """Replay both complete time ranges while reporting incomplete policy provenance."""
    destination.mkdir(parents=True, exist_ok=True)
    bounds = evidence['bounds']
    windows = []
    for label, lo, hi in zip(['baseline', 'pilot'], bounds, bounds[1:]):
        rows = []
        def add(pr: int, at: str, operation: str, source: str) -> None:
            if lo <= at < hi:
                rows.append(dict(repo='Rusty-Mill/rusty_mill', pr=pr, at=timestamp(at),
                                 operation=operation, source=source, snapshot=None))
        for p in evidence['pulls']:
            add(p['pr'], p['created_at'], 'create', p['source'])
            if p['merged_at']:
                add(p['pr'], p['merged_at'], 'merge', p['source'])
            elif p['closed_at']:
                add(p['pr'], p['closed_at'], 'close', p['source'])
        for e in evidence['timelines']:
            kind = {'added_to_merge_queue': 'enqueue', 'removed_from_merge_queue': 'remove'}.get(e['event'])
            if kind:
                add(e['pr'], e['created_at'], kind, e['source'])
        rows.sort(key=lambda r: (r['at'], r['pr'], r['operation']))
        document = dict(version=VERSION, now=timestamp(hi), policy=dict(repo='Rusty-Mill/rusty_mill',
                        reviewers=[], authorizers=[], synthetic=False), events=[], historical=rows)
        write_json(destination / f'{label}-input.json', document)
        with tempfile.TemporaryDirectory() as temp:
            output = replay(document, Path(temp) / 'disposable.db')
        write_json(destination / f'{label}-output.json', output)
        discrepancies = [r for r in output['historical'] if r['discrepancy']]
        with (destination / f'{label}-discrepancies.csv').open('w', newline='') as file:
            writer = csv.DictWriter(file, lineterminator='\n', fieldnames=['repo', 'pr', 'at', 'operation', 'stage', 'source', 'discrepancy', 'reasons'])
            writer.writeheader()
            writer.writerows({k: '|'.join(r[k]) if k == 'reasons' else r[k] for k in writer.fieldnames} for r in discrepancies)
        def opened(at: str) -> list[int]:
            return [p['pr'] for p in evidence['pulls'] if p['created_at'] < at
                    and (p['closed_at'] is None or p['closed_at'] >= at)]
        count = Counter(r['operation'] for r in rows)
        initial, final = opened(lo), opened(hi)
        windows.append(dict(window=label, start=lo, end_exclusive=hi, counts=dict(count),
                            initial_open=initial, final_open=final,
                            inventory_equation_holds=len(initial) + count['create'] - count['merge'] - count['close'] == len(final),
                            simulated_admissions=sum(r['simulated_eligible'] for r in output['historical']),
                            historical_admission_observations=count['merge'] + count['enqueue'],
                            admission_observations_by_stage=dict(Counter(r['stage'] for r in output['historical']
                                                                        if r['operation'] in {'enqueue', 'merge'})),
                            missing_provenance_by_stage=dict(Counter(r['stage'] for r in discrepancies
                                                                    if r['discrepancy'] == 'missing_provenance')),
                            discrepancies=dict(Counter(r['discrepancy'] for r in discrepancies)),
                            provenance_complete_admission_observations=0,
                            policy_replay_complete=False))
    summary = dict(version=VERSION, simulated_only=True, windows=windows,
                   public_prs=len(evidence['pulls']), timeline_rows=len(evidence['timelines']),
                   search_coverage=evidence['search_coverage'],
                   unknowns=['private owner-decision ledger unavailable (download proxy HTTP 403)',
                             'current-head review, authorization, holds and dependencies at each historical admission',
                             'historical required-check and immutable group provenance for all admissions',
                             'search/API retention or deleted records outside accessible evidence'],
                   gain_claim='No proven overall throughput or controller-effort gain.')
    write_json(destination / 'coverage.json', summary)
    return summary


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('evidence', type=Path)
    parser.add_argument('destination', type=Path)
    args = parser.parse_args()
    print(json.dumps(report(json.loads(args.evidence.read_text()), args.destination), sort_keys=True))


if __name__ == '__main__':
    main()
