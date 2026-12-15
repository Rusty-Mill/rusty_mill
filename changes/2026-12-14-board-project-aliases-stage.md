---
category: Added
changelog: Mill Board projects can carry aliases and a stage, reported by board_projects, so other tools look projects up from the board.
---
## 2026-12-14 - Mill Board project aliases and stage

- **Added:** a project in the version 2 registry file may list `aliases` and a `stage` (`idea`, `designed`, `built`). `board_projects` reports them, and `Projects::resolve` maps a name or alias (ignoring case) to the project. Aliases must be unique across project, repository and alias names. Part of card #1801 (D1117: Mill Board owns the project registry).
- **Known limitations:** set through `settings_projects_set` with a full `registry`; there is no single-project edit tool yet. remind-me does not read from the board yet.
