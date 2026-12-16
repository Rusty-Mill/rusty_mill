"""Uninstalled P2 verifier for authenticated work-boundary/plan/upload evidence.

The read port is privileged application wiring. It must authenticate constituent
jobs, their actual captures and tested-workflow plan plus the immutable upload;
neither JSON claims nor GitHub run-level artifact metadata implement that port.
No signing service, credential lookup, producer or transport is installed here.
"""
from __future__ import annotations

from dataclasses import dataclass
import copy
import hashlib
from typing import Callable

from ci_plan import required_job_keys
import integration_checkout as checkout


@dataclass(frozen=True)
class RunEvidence:
    """Authenticated read result; constructed only by the trusted injected port.

    Each work item is {context, receipt, matrix}; each expansion is
    {id, key, name, mode, matrix}. The port authenticates skipped plan decisions
    and workflow bytes at workflow_commit/tree independently of the manifest.
    """
    request: checkout.ProducerRequest
    workflow: str
    workflow_commit: str
    workflow_tree: str
    jobs: list[dict]
    expansions: list[dict]
    work: list[dict]


class JobEvidenceVerifier:
    """Issue only through the existing ProducerBoundary's per-call capability."""
    def __init__(self, read: Callable[[checkout.ProducerRequest], RunEvidence] | None = None) -> None:
        self.read = read

    def verify(self, request: checkout.ProducerRequest, manifest: dict,
               issue: Callable[[checkout.ProducerRequest], object]) -> object:
        if self.read is None:
            raise ValueError('job_authenticated_evidence_port_unavailable')
        proof = copy.deepcopy(self.read(request))
        if (not isinstance(proof, RunEvidence) or proof.request != request
                or hashlib.sha256(checkout.canonical(manifest)).hexdigest() != request.manifest_digest):
            raise ValueError('job_immutable_upload_binding')
        context = {k: getattr(request, k) for k in ['repository', 'repository_id', 'workflow_id',
                    'workflow', 'event', 'provider_head', 'run_id', 'attempt']}
        if (not isinstance(proof.workflow, str) or not 0 < len(proof.workflow.encode()) <= checkout.MAX_BYTES
                or len(proof.jobs) > 513 or manifest['required_keys'] != required_job_keys(proof.workflow)):
            raise ValueError('job_tested_workflow_plan_binding')
        if (len(proof.expansions) != len(manifest['jobs']) or len(proof.work) != len(manifest['jobs'])
                or len(proof.expansions) > 512):
            raise ValueError('job_complete_matrix_coverage')
        expansions = {p['id']: p for p in proof.expansions}
        work = {p['receipt']['id']: p for p in proof.work}
        if len(expansions) != len(proof.expansions) or len(work) != len(proof.work):
            raise ValueError('job_duplicate_capture_or_expansion')
        for receipt in manifest['jobs']:
            expansion, capture = expansions.get(receipt['id']), work.get(receipt['id'])
            if (expansion is None or capture is None or set(capture) != {'context', 'receipt', 'matrix'}
                    or set(expansion) != {'id', 'key', 'name', 'mode', 'matrix'}
                    or capture['context'] != context or capture['receipt'] != receipt
                    or expansion['matrix'] != capture['matrix'] or not isinstance(capture['matrix'], dict)
                    or len(checkout.canonical(capture['matrix'])) > 16384
                    or any(expansion[k] != receipt[k] for k in ['id', 'key', 'name', 'mode'])):
                raise ValueError('job_actual_work_boundary_matrix_binding')
        actual = next((r['checkout'] for r in manifest['jobs'] if r['mode'] == 'executed'), None)
        if (actual is None or actual['commit'] != proof.workflow_commit
                or actual['tree'] != proof.workflow_tree or not checkout.SHA.fullmatch(actual['tree'])
                or not isinstance(actual['parents'], list) or len(actual['parents']) != 2
                or any(not isinstance(p, str) or not checkout.SHA.fullmatch(p) for p in actual['parents'])
                or request.event not in {'pull_request', 'merge_group'}
                or request.event == 'pull_request' and actual['parents'][1] != request.provider_head):
            raise ValueError('job_workflow_checkout_binding')
        gates = [j for j in proof.jobs if j['id'] == request.producer_job_id]
        if (len(gates) != 1 or gates[0]['name'] != 'required-gate'
                or gates[0]['run_id'] != request.run_id or gates[0]['run_attempt'] != request.attempt
                or gates[0]['head_sha'] != request.provider_head
                or gates[0]['status'] != 'completed' or gates[0]['conclusion'] != 'success'):
            raise ValueError('job_aggregate_producer_attempt_binding')
        checkout.verify_record(manifest, context, proof.jobs, gates[0], actual['tree'], *actual['parents'])
        # The exact archive/manifest digests, immutable artifact id and producer
        # are in request, matched above to the independently authenticated read.
        return issue(request)
