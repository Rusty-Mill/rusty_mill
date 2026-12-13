---
category: Added
changelog: Mill Board looks up a repo file's current version (last commit on its path) so board_where and pinned-ref staleness work.
---
## 2026-12-13 - Mill Board version source for pinned documents (card #1783)

- **Added:** `GithubVersions`, a `Versions` source: a `file:` ref's version is the last commit touching its path on the default branch (`GET /repos/O/N/commits?path=P&per_page=1`, no `sha`), after a `contents` check that the path still exists (a deleted or renamed path has no version). The GitHub sync owns it: it is set when the sync starts or its settings change and removed when they are cleared, so a rotated or cleared token is never used. No new flag, dependency or schema change. `board_where` now shows `version` for `file:` homes, and pinned `file:` refs can be marked stale.
- **Known limitations:** `file:` refs only; artifacts and Docs report no version. Pins compare by exact commit sha, so a short sha reads as stale. The token needs contents read on the repo; without it the version is absent. Nothing is cached, so each lookup is two API calls.
