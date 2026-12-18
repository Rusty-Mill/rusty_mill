---
category: Fixed
changelog: Serialize shared Git worktree administration so concurrent turn cleanup cannot read partially removed sibling metadata.
---
## 2026-12-16 - Repository-scoped worktree administration

- **Fixed:** use one private repository-scoped guard around worktree creation,
  pruning, removal and library access to admin records across host processes.
  Task execution stays parallel and unrelated repositories stay independent.
- **Recovery** uses Rust 1.89 file locking and the existing rusty_libc and
  rusty_win32 crates. On Windows, mill-runner, rusty_orch and bbp
  supervise Git by re-executing themselves without a companion executable.
- Windows package-only rusty_orch tests re-enter their own Cargo-built executable
  even when the workspace test helper is not built.
- **Tests** cover idle death, an active Git index transaction, a surviving
  filter descendant, unknown settlement and incomplete sibling metadata.
- **Limits** include external Git and repository replacement. Unconfirmed
  completion blocks further mutation. Descendant supervision covers Linux
  and Windows.
