---
category: Added
changelog: Mill Board looks up a repo file's current version (last commit on its path) so board_where and pinned-ref staleness work.
---
## 2026-12-13 - Mill Board version source for pinned documents (card #1783)

- **Added:** `GithubVersions`, a `Versions` source for `file:` refs, all read at one commit of the default branch (the snapshot): that commit and its root tree, one git tree read per directory down to the path, and the last commit touching the path as of the snapshot. The entry must be a regular file by git mode (`100644` or `100755`) and every directory on the way a plain tree, so a symlink, submodule, directory, deleted or renamed path has no version; the Contents API is not used, since it follows links. A failed or truncated read is an error, never absence. The GitHub sync owns the source: it is set when the sync starts or its settings change and removed when they are cleared, so a rotated or cleared token is never used. No new flag, dependency or schema change. `board_where` now shows `version` for `file:` homes, and pinned `file:` refs can be marked stale.
- **Known limitations:** `file:` refs only; artifacts and Docs report no version. Pins compare by exact commit sha, so a short sha reads as stale. The token needs contents read on the repo; without it the version is absent. Nothing is cached, so each lookup is two calls plus one per directory in the path (at most 16 deep).
