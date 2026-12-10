---
category: Added
changelog: Added an offline deterministic integration-policy replay and disposable transactional simulation ledger.
---
## 2026-12-09 - Offline integration replay

- **Added:** one pure typed fail-closed eligibility evaluator, immutable integration identities, atomic SQLite inbox/decision/intent/receipt recording, file-only replay and reproducible public-window discrepancy reports.
- **Validation:** synthetic positive and negative controls, stale #2255 group events, duplicate/out-of-order delivery, lost acknowledgement and process crash/restart at every transaction boundary.
- **Added:** optional local-only owner-observation joins, computed replay deltas, per-row gate gaps and an exact public-evidence recovery plan; no cross-entry/head authorization inference.
- **Fixed:** distinguish pre-enqueue gates from queued finality; separate intent/group recovery keys, reject incompatible CI run-ID reuse, and require trusted denial authority in discrepancy classification (card #1784).
- **Fixed:** preserve the original CI-tested base separately from the protected group first parent; verify an attributable original-intent receipt and require explicit authority for base advance, holding when it is absent.
- **Fixed:** persist verified original-intent CI bindings atomically at their original decision time, including embedded-only finality and historical contradiction accounting; unverified claims cannot seed the registry.
- **Known limitations:** simulation only; historical permission provenance is incomplete. No live adapter, retry scheduler, workflow changes, rollout or proven throughput gain.
