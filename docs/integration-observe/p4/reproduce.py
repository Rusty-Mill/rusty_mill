"""Run the actual offline CLI on sealed synthetic variants and crash boundaries."""
import argparse
import json
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / '.github/scripts'))
import integration_replay as core
from test_integration_advisory import FIXTURES, variants, write_bundle


def reproduce():
    reports = []
    def summarized(name, report, **extra):
        row = report['rows'][0]
        return dict(case=name, report_sha256=core.digest(report), **extra,
                    **{k: row[k] for k in ['identity', 'next_action', 'reasons', 'source_gaps',
                                          'integrity_holds', 'snapshot_hash', 'receipt']})
    with tempfile.TemporaryDirectory() as temporary:
        work = Path(temporary)
        def run(fixture, db, at=200, crash=None):
            command = [sys.executable, str(ROOT / '.github/scripts/integration_advisory.py'),
                       '--sealed-fixture', str(fixture), '--db', str(db), '--at', str(at)]
            if crash:
                command += ['--crash-at', crash]
            result = subprocess.run(command, capture_output=True, text=True)
            if crash:
                assert result.returncode == {'before_commit': 71, 'after_commit': 72}[crash], result.stderr
                return None
            assert result.returncode == 0, result.stderr
            return json.loads(result.stdout)
        for name, data, owner, expected in variants():
            fixture = write_bundle(work / name, data, owner)
            db = work / (name + '.db')
            report = run(fixture, db)
            assert report['rows'][0]['next_action'] == expected, name
            assert report == run(fixture, db), name + ': duplicate changed report'
            reports.append(summarized(name, report, input_sha256=core.digest(dict(capture=data, owner=owner))))
            if name == 'complete':
                positive = report
        assert positive == run(FIXTURES, work / 'independent.db')
        stale = run(FIXTURES, work / 'independent.db', at=300)
        assert stale['rows'][0]['next_action'] == 'evidence missing/stale'
        reports.append(summarized('stale_after_restart', stale))
        for crash in ['before_commit', 'after_commit']:
            db = work / (crash + '.db')
            run(FIXTURES, db, crash=crash)
            recovered = run(FIXTURES, db)
            assert recovered == positive
            assert run(FIXTURES, db) == positive
            reports.append(summarized(crash + '_recovery', recovered))
    return dict(version=1, fixture_only=True, complete_readout=positive, cases=reports, live_requests=0,
                validation='Actual CLI; duplicate, independent restart and crash recovery reports compare exactly.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    args.output.write_text(json.dumps(reproduce(), indent=2, sort_keys=True) + '\n')
