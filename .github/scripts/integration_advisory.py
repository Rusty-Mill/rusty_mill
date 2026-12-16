"""Offline P4 composition of sealed fake reads and the existing ledger report.

No service exchange, credentials, polling, action port or live verifier is installed.
Seals provide reproducibility, never authentication or writer qualification.
"""
from __future__ import annotations

import argparse
from dataclasses import asdict
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import stat
from typing import Any

import integration_checkout as checkout
import integration_observe as adapter
from integration_owner_authority import _CanonicalAuthority
import integration_readers as readers
import integration_replay as core
import integration_service_fixture as fake
import integration_services as services
import integration_shadow as shadow


def _read_fixture_bytes(path: Path, limit: int) -> bytes:
    # Inspect the opened file, then bound the actual read even if it grows.
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(descriptor, 'rb') as stream:
        metadata = os.fstat(stream.fileno())
        if not stat.S_ISREG(metadata.st_mode) or metadata.st_size > limit:
            raise ValueError('sealed_fixture_size_or_link')
        data = stream.read(limit + 1)
    if len(data) > limit:
        raise ValueError('sealed_fixture_size_or_link')
    return data


def _aliases(left: Path, right: Path) -> bool:
    if left.resolve() == right.resolve():
        return True
    try:
        return left.samefile(right)
    except FileNotFoundError:
        return False


def _validate_paths(directory: Path, db: Path, output: Path | None) -> None:
    """Refuse existing or lexical input/output collisions before any store write."""
    inputs = [directory / name for name in ['seal.json', 'capture.json', 'owner.json']]
    # SQLite follows a database symlink and may use its resolved sidecar names.
    sqlite_suffixes = ['', '-journal', '-wal', '-shm']
    suffixes = sqlite_suffixes + ['.observer.lock', '.observer.json', '.observer.json.tmp']
    writes = [Path(str(db) + suffix) for suffix in suffixes]
    writes += [Path(str(db.resolve()) + suffix) for suffix in sqlite_suffixes]
    if any(_aliases(path, source) for path in writes for source in inputs):
        raise ValueError('sealed_input_ledger_path_conflict')
    if output is not None and any(_aliases(output, path) for path in inputs + writes):
        raise ValueError('advisory_output_path_conflict')


def sealed_fixture(directory: Path) -> dict:
    """Read a bounded disposable bundle; reject missing, changed or extra inputs."""
    seal = directory / 'seal.json'
    manifest = shadow.decode_json(_read_fixture_bytes(seal, adapter.MAX_BYTES))
    if (set(manifest) != {'version', 'fixture_only', 'sha256'} or type(manifest['version']) is not int
            or manifest['version'] != 1 or manifest['fixture_only'] is not True):
        raise ValueError('sealed_fixture_required')
    if set(manifest['sha256']) != {'capture.json', 'owner.json'}:
        raise ValueError('sealed_fixture_inventory')
    result = {}
    for name, digest in manifest['sha256'].items():
        path = directory / name
        data = _read_fixture_bytes(path, 16 * adapter.MAX_BYTES)
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError('sealed_fixture_digest:' + name)
        result[name] = shadow.decode_json(data)
    if result['capture.json']['fixture_only'] is not True:
        raise ValueError('raw_fixture_required')
    return result


def _has_noncurrent(value: Any) -> bool:
    if isinstance(value, dict):
        return value.get('current') is False or any(_has_noncurrent(v) for v in value.values())
    return isinstance(value, list) and any(_has_noncurrent(v) for v in value)


def compose(result: dict, db: Path, policy: core.Policy) -> dict:
    """Present committed snapshots and receipts without another eligibility policy.

    Action is a display translation of the existing receipt. Failed receipts with
    adapter gaps or noncurrent material evidence are missing/stale; other failures
    are blocked. Only the existing positive receipt can support human review.
    """
    rows = []
    connection = sqlite3.connect(db.as_uri() + '?mode=ro', uri=True)
    try:
        for receipt in result['shadow']['current']:
            body = connection.execute('SELECT body FROM snapshots WHERE hash=?', (receipt['snapshot_hash'],)).fetchone()
            if body is None:
                raise ValueError('receipt_snapshot_missing')
            snapshot = core.snapshot(json.loads(body[0]))
            if core.digest(asdict(snapshot)) != receipt['snapshot_hash']:
                raise ValueError('receipt_snapshot_digest')
            material = shadow.material_snapshot(snapshot, policy, receipt['evaluated_at'])
            gaps = result['gaps']
            if receipt['would_admit']:
                action = 'evidence supports human review'
            elif gaps or _has_noncurrent(material):
                action = 'evidence missing/stale'
            else:
                action = 'blocked'
            # No queue-entry id or native protected-group attribution is stored
            # in Snapshot. A scoped group SHA cannot manufacture either join.
            rows.append(dict(repository=snapshot.identity.repo, pr=snapshot.identity.pr,
                identity=asdict(snapshot.identity), receipt=receipt['id'],
                snapshot_hash=receipt['snapshot_hash'], evaluated_at=receipt['evaluated_at'],
                observation_hash=receipt['observation_hash'], policy_hash=receipt['policy_hash'],
                core_version=receipt['core_version'], context_hash=receipt['context_hash'],
                observed_at=receipt['observed_at'], reasons=receipt['reasons'],
                integrity_holds=receipt['integrity_holds'], source_gaps=gaps,
                facts=asdict(snapshot), material_evidence=material,
                owner_declaration='captured' if snapshot.state_evidence.source == 'adapter:capture' else 'UNKNOWN',
                owner_revocation='covered by captured authorization' if snapshot.authorization.evidence.origin != 'unknown' else 'UNKNOWN',
                queue_entry_attribution='UNKNOWN', protected_group_attribution='UNKNOWN',
                next_action=action))
    finally:
        connection.close()
    return dict(version=1, fixture_only=True, advisory_only=True, activation='disabled',
                rows=rows, ledger_counts=result['shadow']['counts'],
                limits=['Synthetic fixtures are not live authority or automated queue eligibility.',
                        'Absent attribution stays UNKNOWN; scoped SHAs do not imply native correlation.',
                        'P3 remains blocked. Live observation requires a separate owner decision.'])


def once(directory: Path, db: Path, at: int, crash: str | None = None,
         *, output: Path | None = None) -> dict:
    """Run only fake ports through #2318, #2281 and #2295, then compose a report."""
    _validate_paths(directory, db, output)
    bundle = sealed_fixture(directory)
    data, owner = bundle['capture.json'], bundle['owner.json']
    config = core.record(adapter.Config, data['config'])
    config.validate()
    if not core.integer(at):
        raise ValueError('explicit_time_required')
    exchange = fake.RawExchange(data['http'])
    github = readers.GitHubReads(exchange, readers.InjectedAuth('synthetic-no-credential'),
        config.repository_id, config.app_id, config.workflow_id,
        archives=fake.archives(data, exchange, clock=lambda: at),
        producer=checkout.ProducerBoundary(fake.RawProducerVerifier(data)))
    projections = data.get('board_projections', [])
    positions = [0]
    def project(arguments: dict) -> dict:
        index = positions[0]
        positions[0] += 1
        return projections[min(index, len(projections) - 1)]
    board = readers.MillBoardReads(fake.RawBoard(data['board']), projection=project if projections else None)
    # Fixed synthetic trust profile, exactly the P1B fixture bridge. Input cannot
    # choose a callable, live exchange, verifier implementation or principal.
    authority = _CanonicalAuthority(lambda request: owner, owner='owner', audience='integration-observe',
        policy_revision=1, epoch='00000000-0000-0000-0000-000000000002',
        repository_id=1000, clock=lambda: at).boundary()
    fingerprint = core.digest(dict(mode='sealed-offline-advisory-v1', bundle=bundle))
    result = adapter._commit_once(config, db, at, fingerprint,
        lambda revision, state: services.ServiceObservationSource(config,
            services.ServiceTransport(config, github, board, authority, lambda: at), at, revision, state),
        False, crash)
    policy = core.Policy(config.repository, config.reviewers, config.authorizers, False)
    return compose(result, db.resolve(), policy)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--sealed-fixture', type=Path, required=True)
    parser.add_argument('--db', type=Path, required=True, help='disposable local ledger and checkpoint')
    parser.add_argument('--at', type=int, required=True)
    parser.add_argument('--output', type=Path)
    parser.add_argument('--crash-at', choices=['before_commit', 'after_commit'], help=argparse.SUPPRESS)
    args = parser.parse_args()
    try:
        report = core.canonical(once(args.sealed_fixture, args.db, args.at, args.crash_at, output=args.output)) + '\n'
        if args.output:
            args.output.write_text(report)
        else:
            print(report, end='')
    except (ValueError, KeyError, TypeError, OSError, sqlite3.Error) as exc:
        parser.exit(2, 'offline advisory rejected: ' + str(exc) + '\n')


if __name__ == '__main__':
    main()
