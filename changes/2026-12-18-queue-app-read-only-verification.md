---
category: Added
changelog: Add a manual read-only installation check to the Dottius queue pilot.
---
## 2026-12-18 - Read-only queue App verification

- **Added:** The existing pilot can verify its GitHub App identity and repository scope without an open probe PR. The check uses a read-only token for `Rusty-Mill/rusty_mill` and rejects combined verification and enqueue requests.
- **Known limitations:** No new queue-write route or background automation. Dispatch remains manual from `main` under the existing environment protections.
