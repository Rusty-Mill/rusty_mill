---
category: Added
changelog: Mill Board repo list from GitHub, slice 1: read-only GitHub lister, snapshot and reconcile core (card #1716).
---
## 2026-12-07 - Mill Board repo list from GitHub, slice 1

- **Added:** `repos` module (observed repos by GitHub id, `RepoSource` port, `reconcile` to linked, unassigned, archived, missing or renamed, stale snapshot) and `GithubRepos`, a read-only lister over `/orgs/ORG/repos` and `/user/repos` with boundary validation and a redacted token.
- **Known limitations:** not wired in yet: no refresher, settings, view or flags on projects (slices 2 to 4).
