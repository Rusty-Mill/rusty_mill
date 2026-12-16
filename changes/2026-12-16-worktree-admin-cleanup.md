---
category: Fixed
changelog: Serialize shared Git worktree administration so concurrent turn cleanup cannot read partially removed sibling metadata.
---
## 2026-12-16 - Repository-scoped worktree administration

- **Fixed:** use one private repository-scoped guard around worktree creation,
  pruning, removal and library access to admin records across host processes.
  Task execution stays parallel and unrelated repositories stay independent.
- **Tests:** force the incomplete sibling-admin boundary in disposable real Git
  repositories; keep the existing confined isolation and cleanup assertions.
- **Known limitations:** external Git does not participate; an abandoned lock
  fails closed after a bounded wait and requires verified manual recovery.
