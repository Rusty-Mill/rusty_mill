---
category: Added
changelog: Mill Board repo list from GitHub, slices 2 to 4: hourly refresher with a read-only token, repo flags on projects, duplicate-spelling dry run (card #1716).
---
## 2026-12-07 - Mill Board repo list from GitHub, slices 2 to 4

- **Added:** an hourly refresher and `settings_repos_set` / `_clear` / `_refresh` (token in owner-only `repos.json`, last list in `repos-observed.json`, kept and marked stale when GitHub cannot be read); `board_projects.repo_flags` for archived, vanished and renamed repositories; `settings_repo_set` refuses a slug GitHub does not list; `board_project_spellings`, a dry-run report of project names that differ only in spelling; a "From GitHub" box in Settings > Repositories.
- **Known limitations:** a rename is flagged, not written to the registry; the spelling merge is not built (waits for a go on the dry run); flags are not yet drawn on the board or roadmap.
