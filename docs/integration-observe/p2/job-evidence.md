# Offline job, matrix and immutable-upload verification

Home: this path on main after integration. Follow-up to draft #2419; all workflow
switches stay off and no producer or read transport is installed.

`JobEvidenceVerifier` implements the existing `ProducerBoundary` verifier port.
Its privileged read must independently authenticate the exact immutable archive
id/digest and producer, tested-workflow commit/tree/bytes, provider jobs/attempt,
complete plan/matrix/skips and actual per-job work-boundary captures. The local
manifest, a timestamp, run-level artifact metadata, typed JSON or a self hash
cannot establish that authentication. Default construction remains unavailable.

The verifier binds the complete `ProducerRequest` and manifest digest to that
read, joins every manifest receipt to its independent capture and matrix expansion,
and reuses `required_job_keys` and `verify_record` for complete required work,
provider attempts, skips, actual checkout/tree/ordered parents and unsupported
reuse. Only the existing boundary's per-call capability can issue a result. Missing
jobs, duplicate/partial expansions, inherited attempts, wrong matrix/capture or
changed immutable upload fail closed. No new authority, ledger or signing service
is introduced. RunEvidence is privileged application data, not a file format
that can install a trusted port.

Disposable tests create real clean Git merge checkouts with workflow bytes in
the actual tree, capture both matrix jobs through `ci_qualification.capture`,
materialize the archive via the existing bounded connector reader, decode the
exact archive and authenticate via `ProducerBoundary(JobEvidenceVerifier(...))`.
They reject absent/JSON-asserted authentication, wrong archive/id/producer/attempt,
matrix, actual tree and workflow, incomplete work, inherited jobs and reuse.

```sh
python3 -m unittest discover -s .github/scripts -p 'test_integration_job_evidence.py' -v
```

Real capture/upload attribution and authenticated transport are still deployment
gates. This source adds no service, API, credential discovery, job producer,
upload, artifact publication, dispatch, schedule or queue operation. Ordinary CI
success remains separate from authenticated checkout/artifact evidence.
