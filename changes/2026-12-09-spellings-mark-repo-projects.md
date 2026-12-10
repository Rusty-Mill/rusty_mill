---
category: Changed
changelog: Mill Board board_project_spellings marks a name that is a repository's own project (card #1716).
---
## 2026-12-09 - Spelling report marks repository-named projects

- **Changed:** `board_project_spellings` adds `repo_project` to each spelling: true when the name is also a repository's name, so it is that repository's own project and cannot be removed, only emptied of cards.
- **Known limitations:** there is no merge operation; the two live duplicates were cleaned up by hand.
