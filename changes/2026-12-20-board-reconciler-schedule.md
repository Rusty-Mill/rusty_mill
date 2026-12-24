---
category: Added
changelog: Mill Board can run the reconciler report on a schedule that survives restarts, with stale notes as a separate opt-in (card #1783).
---
## 2026-12-20 - Mill Board reconciler schedule

- **Added:** `--reconcile-secs` (`MILL_BOARD_RECONCILE_SECS`, 0 = off, 604800 = weekly) logs the read-only `board_reconcile` report each period; `--reconcile-report <file>` also replaces that file. `--reconcile-state <file>` keeps the time of the last pass, so a restart keeps the due time (an overdue pass runs at once, a first run waits one period). `--reconcile-notes` additionally posts the one-per-quiet-spell stale notes (`board_stale`) as the `reconciler` actor: the only phase that writes card comments, and off unless asked. The two phases fail separately.
- **Unchanged:** findings are never stored on a card and nothing is closed. The pinned-document check already has its version source: the GitHub sync wires `GithubVersions` when a GitHub config is set.
- **Known limitations:** off by default; without `--reconcile-state` the period counts from each start (uptime-based), so restarts more often than the period postpone the pass; the report is delivered by log and file, not pushed to a person; the 7-day threshold is fixed. Deploying and turning it on is the owner's call.
