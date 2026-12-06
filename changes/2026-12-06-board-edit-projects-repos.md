---
category: Added
changelog: Mill Board admins can set a project's default repository and edit a repository's GitHub slug through MCP and Settings.
---
## 2026-12-06 - Mill Board: edit a project's default repository and a repository's slug

- **Added:** `settings_project_link` takes `make_default: true` to make a linked repository the project's default (Settings > Projects gets a "Make default" button), and the new admin tool `settings_repo_set {repo, github?}` sets or clears a repository's GitHub slug without replacing the whole registry.
- **Known limitations:** renaming a project or repository is not included; it must re-key cards, milestones, statuses and agent limits and is left for a decision.
- **Added:** `settings_project_adopt {project, repo, paths}` (and a "Move into repository" row in Settings > Projects) gives a repository's own project a location: it becomes an ordinary project owning `paths` in `repo`, and the repository named after it is removed. Before, such a project had no paths to edit, so a second project had to be created beside it.
