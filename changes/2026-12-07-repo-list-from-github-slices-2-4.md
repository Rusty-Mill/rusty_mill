---
category: Added
changelog: Mill Board repo list from GitHub, slices 2 to 4: hourly refresher with a read-only token, repo flags on projects, duplicate-spelling dry run (card #1716).
---
## 2026-12-07 - Mill Board repo list from GitHub, slices 2 to 4

- **Added:** an hourly refresher and `settings_repos_set` / `_clear` / `_refresh` (token in owner-only `repos.json`, last list in `repos-observed.json`, kept and marked stale when GitHub cannot be read; turning it off clears the list and its saved copy, and a read in flight is dropped); `board_projects.repo_flags` for archived, vanished and renamed repositories; a slug GitHub does not list is refused wherever the registry changes (`settings_repo_set`, `settings_projects_set`, link, adopt), slugs already held excepted; `board_project_spellings`, a dry-run report of project names that differ only in spelling; a "From GitHub" box in Settings > Repositories.
- **Security:** a `user` owner is read through `/user/repos` only when the token is that user's own (`GET /user`); any other user's repositories come from their public list, never through another account. A stored token stays on the host it was saved for: `settings_repos_set` and `settings_github_set` refuse a new API scheme, host or port unless the token is given again (the same base keeps it).
- **Known limitations:** a rename is flagged, not written to the registry; the spelling merge is not built (waits for a go on the dry run); flags are not yet drawn on the board or roadmap.
