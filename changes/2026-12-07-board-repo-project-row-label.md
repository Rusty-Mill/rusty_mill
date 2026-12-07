---
category: Fixed
changelog: Mill Board Settings names the repository a repository's own project lives in, and its Move dropdown no longer reads like a repository picker.
---
## 2026-12-07 - Mill Board: clearer repository-project row

- **Fixed:** on Settings > Projects, a repository's own project (for example rusty_jev) now reads "in repository rusty_jev". Its Move dropdown starts with a "move to another repository…" placeholder, and Move refuses until one is chosen. Before, the dropdown silently left that repository out and looked like a repository list missing an entry.
- **Known limitations:** a repository's own project still cannot link other repositories; the registry reserves a project name equal to a repository name for it.
