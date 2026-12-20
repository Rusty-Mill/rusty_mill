---
category: Changed
changelog: Mill Board repositories no longer make a project of their own; projects link whole repositories or folders on purpose, with a catch-all for shared ones.
---
## 2026-12-20 - Mill Board: a repository is just a repository

- **Changed:** the projects registry is version 3. A repository has no implicit project; a project links a whole repository (no paths) or named folders, and one project per shared repository may be marked catch-all (owns the paths nobody claims; a whole-repository link is one already). Adding a repository from GitHub (`settings_repo_set`, Settings > Repositories > Add from GitHub) creates no project. `settings_project_link` takes `catch_all`; `project_add` with no paths links the whole repository.
- **Changed:** an older registry file (flat, `repos`, version 2) loads and is migrated once at start: each implicit repository project becomes an ordinary project of the same name, and a repository project that duplicates the only project linked to its repository folds into that project (its cards move, its name stays as an alias). The migrated file is written as version 3.
- **Known limitations:** `board_projects` keeps its shape. The `default` Inbox project still sits on a hidden pseudo-repository `default`; retiring it waits for Nano. A version 3 file is unreadable by a binary from before this change.
