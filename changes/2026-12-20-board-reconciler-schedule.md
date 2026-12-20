---
category: Added
changelog: Mill Board can run the reconciler on a schedule (--reconcile-secs): stale notes plus a logged, optionally filed, disagreement report (card #1783).
---
## 2026-12-20 - Mill Board reconciler schedule

- **Added:** `--reconcile-secs` (`MILL_BOARD_RECONCILE_SECS`, 0 = off, 604800 = weekly) starts a timer that, each period, posts the one-per-quiet-spell stale notes (`board_stale`) as the `reconciler` actor and logs the `board_reconcile` report; `--reconcile-report <file>` also replaces that file with the latest report. The first pass waits one period. Report findings are still never stored on a card, and nothing is closed.
- **Unchanged:** the pinned-document check already has its version source: the GitHub sync wires `GithubVersions` when a GitHub config is set.
- **Known limitations:** off by default; the report is delivered by log and file, not pushed to a person; the 7-day threshold is fixed. Deploying and turning it on is the owner's call.
