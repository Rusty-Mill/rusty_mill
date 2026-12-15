"""Inert tested-checkout contract; provenance joins only, no eligibility engine.

A privileged injected verifier must authenticate the exact producer, immutable
archive and every required job receipt against the workflow/plan in the tested
tree. Neither a ZIP's claims nor GitHub's run-level artifact metadata do that.
There is no default verifier, uploader, credential discovery or network client.
"""
from __future__ import annotations

from dataclasses import dataclass
import hashlib
import io
import json
import re
import stat
from typing import Callable, Protocol
import zipfile

from ci_plan import TESTED_RECORD_FILE

CHECKOUT_FILE = 'tested-checkout-v1.json'
SCHEMA = 'rusty-mill-tested-checkout-v1'
MAX_BYTES = 1024 * 1024
SHA = re.compile(r'[0-9a-f]{40}')


def canonical(value: object) -> bytes:
    """Encode deterministic evidence bytes; no authority is implied by a hash."""
    return json.dumps(value, sort_keys=True, separators=(',', ':'), allow_nan=False).encode()


def _unique(pairs: list[tuple]) -> dict:
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError('checkout_duplicate_json_key')
        result[key] = value
    return result


def archive_record(blob: bytes) -> tuple[dict, str, str]:
    """Read the two exact bounded regular members, rejecting unsafe ZIPs."""
    if not isinstance(blob, bytes) or not 0 < len(blob) <= MAX_BYTES:
        raise ValueError('checkout_archive_budget')
    try:
        with zipfile.ZipFile(io.BytesIO(blob)) as archive:
            members = archive.infolist()
            names = [m.filename for m in members]
            if names.count(TESTED_RECORD_FILE) != 1:
                raise ValueError('tested_record_missing_or_ambiguous')
            if sorted(names) != sorted([TESTED_RECORD_FILE, CHECKOUT_FILE]):
                raise ValueError('checkout_archive_members')
            if sum(m.file_size for m in members) > MAX_BYTES:
                raise ValueError('checkout_archive_member_budget')
            for member in members:
                kind = stat.S_IFMT(member.external_attr >> 16)
                if (member.is_dir() or kind not in {0, stat.S_IFREG} or member.flag_bits & 1
                        or not 0 < member.file_size <= MAX_BYTES):
                    raise ValueError('checkout_archive_unsafe_member')
            legacy = archive.read(TESTED_RECORD_FILE).decode('utf-8').split()
            record = json.loads(archive.read(CHECKOUT_FILE), object_pairs_hook=_unique)
    except (zipfile.BadZipFile, UnicodeError, RuntimeError, NotImplementedError) as exc:
        raise ValueError('checkout_archive_invalid') from exc
    if len(legacy) != 2 or any(not SHA.fullmatch(v) for v in legacy):
        raise ValueError('tested_record_shape')
    return record, legacy[0], legacy[1]


@dataclass(frozen=True)
class ProducerRequest:
    """Exact immutable join to authenticate, including the complete manifest hash.

    The verifier must independently establish required_keys and all expanded
    jobs from the tested workflow/plan; authenticate each executed job's clean
    checkout at its work boundary; and bind the producer and archive ID/digest
    to this run/attempt. Timestamps or payload attempt fields alone are invalid.
    Planned-out jobs require authenticated plan decisions. Reused jobs remain
    unknown in v1; inherited results never count as execution in a new attempt.
    """
    repository: str
    repository_id: int
    workflow_id: int
    workflow: str
    event: str
    provider_head: str
    run_id: int
    attempt: int
    artifact_id: int
    archive_digest: str
    producer_job_id: int
    manifest_digest: str


class ProducerVerifier(Protocol):
    """Privileged service wiring only; input JSON cannot select a verifier."""
    def verify(self, request: ProducerRequest, manifest: dict,
               issue: Callable[[ProducerRequest], object]) -> object: ...


class _VerifiedProducer:
    def __init__(self, request: ProducerRequest, token: object) -> None:
        self.request, self.token = request, token


class ProducerBoundary:
    """Accept a per-call verification capability, never a typed success flag."""
    def __init__(self, verifier: ProducerVerifier | None = None) -> None:
        self.verifier = verifier

    def authenticate(self, request: ProducerRequest, manifest: dict) -> None:
        if self.verifier is None:
            raise ValueError('checkout_authenticated_producer_unavailable')
        token = object()
        def issue(bound: ProducerRequest) -> object:
            if bound != request:
                raise ValueError('checkout_producer_binding')
            return _VerifiedProducer(bound, token)
        try:
            # Give the verifier a detached copy so it cannot change checked facts.
            result = self.verifier.verify(request, json.loads(canonical(manifest)), issue)
        except Exception:
            raise ValueError('checkout_producer_verification_failed') from None
        if not isinstance(result, _VerifiedProducer) or result.token is not token or result.request != request:
            raise ValueError('checkout_unverified_producer')


def verify_record(record: dict, context: dict, jobs: list[dict], gate: dict,
                  tree: str, base: str, source_head: str) -> dict:
    """Join complete required job receipts to exact attempt jobs and checkouts.

    The returned checkout is an immutable anchor to fetch, not GitHub's current
    synthetic PR merge ref. This function does not authenticate the producer.
    """
    if not isinstance(record, dict) or set(record) != {
            'schema', *context, 'producer_job_id', 'required_keys', 'jobs'}:
        raise ValueError('checkout_record_shape')
    if (record['schema'] != SCHEMA
            or any(type(record[k]) is not type(v) or record[k] != v for k, v in context.items())):
        raise ValueError('checkout_context_binding')
    if type(record['producer_job_id']) is not int or record['producer_job_id'] != gate['id']:
        raise ValueError('checkout_wrong_producer')
    keys, receipts = record['required_keys'], record['jobs']
    if (not isinstance(keys, list) or not keys or any(not isinstance(k, str) or not k for k in keys)
            or len(keys) != len(set(keys)) or not isinstance(receipts, list) or not receipts):
        raise ValueError('checkout_required_coverage')
    by_id = {j['id']: j for j in jobs}
    if len(by_id) != len(jobs):
        raise ValueError('checkout_duplicate_provider_job')
    seen = set(); covered = set(); executed = []
    for receipt in receipts:
        if not isinstance(receipt, dict) or set(receipt) != {'id', 'key', 'name', 'mode', 'checkout'}:
            raise ValueError('checkout_job_shape')
        job_id = receipt['id']
        if type(job_id) is not int or job_id <= 0 or job_id in seen or job_id == gate['id']:
            raise ValueError('checkout_duplicate_or_invalid_job')
        seen.add(job_id)
        job = by_id.get(job_id)
        if (job is None or receipt['key'] not in keys or job['name'] != receipt['name']
                or job['run_id'] != context['run_id'] or job['run_attempt'] != context['attempt']
                or job['head_sha'] != context['provider_head'] or job['status'] != 'completed'):
            raise ValueError('checkout_job_attempt_binding')
        covered.add(receipt['key'])
        if receipt['mode'] == 'planned_out':
            if job['conclusion'] != 'skipped' or receipt['checkout'] is not None:
                raise ValueError('checkout_plan_binding')
            continue
        if receipt['mode'] != 'executed' or job['conclusion'] != 'success':
            raise ValueError('checkout_unproven_execution_or_reuse')
        checkout = receipt['checkout']
        if (not isinstance(checkout, dict) or set(checkout) != {'commit', 'tree', 'parents'}
                or not isinstance(checkout['commit'], str) or not SHA.fullmatch(checkout['commit'])
                or checkout['tree'] != tree or checkout['parents'] != [base, source_head]):
            raise ValueError('checkout_tree_or_ordered_parent_binding')
        if context['event'] == 'merge_group' and checkout['commit'] != context['provider_head']:
            raise ValueError('checkout_group_commit_binding')
        executed.append(checkout)
    if (covered != set(keys) or seen | {gate['id']} != set(by_id) or not executed
            or any(c != executed[0] for c in executed)):
        raise ValueError('checkout_required_coverage')
    return executed[0]


def producer_request(context: dict, artifact_id: int, blob: bytes, record: dict) -> ProducerRequest:
    """Bind authentication to exact archive bytes and deterministic manifest."""
    return ProducerRequest(**context, artifact_id=artifact_id,
        archive_digest='sha256:' + hashlib.sha256(blob).hexdigest(),
        producer_job_id=record['producer_job_id'], manifest_digest=hashlib.sha256(canonical(record)).hexdigest())
