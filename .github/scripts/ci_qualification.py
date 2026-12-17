"""Inert work-boundary capture and gate assembly for the existing P2 contract.

No installed job/artifact authentication exists. Local captures are untrusted
until the existing ProducerBoundary independently authenticates the complete
archive, producer, required matrix/skips and exact attempt. No new signer exists.
"""
from __future__ import annotations

import argparse
import io
import zipfile

import ci_plan
import integration_checkout as checkout

# Source constant, not a repository variable, event field or workflow input.
ENABLED = False


def capture(context: dict, *, key: str, name: str, job_id: int, cwd: str) -> dict:
    """Record actual clean work-boundary Git state; this alone is NOT evidence."""
    if (type(job_id) is not int or job_id <= 0 or not key or not name
            or context['repository'] != 'Rusty-Mill/rusty_mill'
            or context['repository_id'] != 1347460591 or context['workflow_id'] != 343040942
            or context['workflow'] != '.github/workflows/ci.yml'
            or context['event'] not in {'pull_request', 'merge_group'}
            or any(type(context[n]) is not int or context[n] <= 0 for n in ['run_id', 'attempt'])
            or not checkout.SHA.fullmatch(context['provider_head'])):
        raise ValueError('qualification_capture_context')
    return dict(context=dict(context), receipt=dict(id=job_id, key=key, name=name,
                mode='executed', checkout=ci_plan.tested_checkout(cwd)))


def aggregate(context: dict, captures: list[dict], *, jobs: list[dict], gate: dict,
              planned_out: list[dict], workflow: str, artifact_id: int,
              producer: checkout.ProducerBoundary | None = None) -> bytes:
    """Assemble both existing files only after independent P2 authentication.

    Workflow text, expansion/skip decisions, job ids, receipt provenance and
    artifact identity are privileged verifier inputs, never trusted by self hash.
    Reuse and inherited retries remain unknown under verify_record's v1 rules.
    """
    if not captures or any(c['context'] != context for c in captures):
        raise ValueError('qualification_capture_attempt_binding')
    receipts = [c['receipt'] for c in captures] + planned_out
    actual = captures[0]['receipt']['checkout']
    record = dict(schema=checkout.SCHEMA, **context, producer_job_id=gate['id'],
                  required_keys=ci_plan.required_job_keys(workflow), jobs=receipts)
    checkout.verify_record(record, context, jobs, gate, actual['tree'], *actual['parents'])
    output = io.BytesIO()
    with zipfile.ZipFile(output, 'w') as archive:
        for name, data in [(ci_plan.TESTED_RECORD_FILE, actual['tree'] + ' ' + actual['parents'][0] + '\n'),
                           (checkout.CHECKOUT_FILE, checkout.canonical(record))]:
            info = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
            archive.writestr(info, data)
    blob = output.getvalue()
    request = checkout.producer_request(context, artifact_id, blob, record)
    (producer or checkout.ProducerBoundary()).authenticate(request, record)
    return blob


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('phase', choices=['capture', 'aggregate'])
    parser.add_argument('--job-key', required=True)
    args = parser.parse_args()
    if not ENABLED:
        return
    # There is intentionally no credential lookup or operational fixture option.
    # Both hooks fail closed until existing infrastructure can authenticate
    # executed job id/matrix/attempt and bind its upload to immutable artifact id.
    parser.exit(2, 'P2 UNKNOWN: authenticated job/work-boundary-to-artifact/attempt transport unavailable\n')


if __name__ == '__main__':
    main()
