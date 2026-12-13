---
category: Added
changelog: Mill Board looks up a repo file's current version (last commit on its path) so board_where and pinned-ref staleness work.
---
## 2026-12-13 - Mill Board version source for pinned documents (card #1783)

- **Added:** `GithubVersions`, a `Versions` source over `GET /repos/O/N/commits?path=P&per_page=1` (default branch, never the branch head). Wired from the existing GitHub config and token, so no new flag, dependency or schema change. `board_where` now shows `version` for `file:` homes, and pinned `file:` refs can be marked stale.
- **Known limitations:** `file:` refs only; artifacts and Docs report no version. Pins compare by exact commit sha, so a short sha reads as stale. The token needs contents read on the repo; without it the version is absent. Nothing is cached, so each lookup is one API call.
