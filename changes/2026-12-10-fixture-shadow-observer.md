---
category: Added
changelog: Add a fixture-only shadow observation boundary with immutable timed SQLite receipts.
---
## 2026-12-10 - Fixture-only integration shadow observations

- **Added:** a local-file observation port and separate transactional shadow ledger reusing Phase 1 eligibility, with explicit time, expiry after restart, immutable labels/receipts and retained provenance conflicts.
- **Fixed:** retain superseded revision bindings, bind labels to frozen effective CI/quarantine context, and preserve cumulative material-case counts and discrepancy receipts across restart and later clean polls.
- **Fixed:** ignore collection order for material case counting while retaining exact source evidence, labels, provenance hashes and parent ordering.
- **Fixed:** reject contradictory deliveries before they can supply revision or CI bindings. Bind each label to the original observation, snapshot, evaluator version and frozen evaluation context.
- **Validation:** 34 distinct synthetic labeled snapshots, zero false admissions, CLI crash/restart and lost-acknowledgement coverage.
- **Known limitations:** no live adapter or observation run; independent real-run labels and any rollout require separate authorization. No changes to Phase 1 replay or reports.
