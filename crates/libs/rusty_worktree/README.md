# rusty_worktree

Git worktrees that share one repository's object store. Each task or card
gets its own working tree under a directory the caller chooses, branched or
detached from a base, while objects are stored once in the repository.

Every command runs the `git` CLI with `GIT_*` variables removed and hooks
off, and every command that acts on a worktree names its git directory
explicitly, so a rewritten `.git` file inside a worktree cannot point the
caller somewhere else. That matters when untrusted code edits the worktree:
a sandboxed process may write the worktree, read `Repo::git_dir`, and leave
staging and commits to the caller.

Used by mill-runner (a worktree per card) and by BBP's confined harnesses
(a worktree per turn).

Worktree administration is serialized per canonical repository, across processes
and independently opened `Repo` values. One private `.git/rusty-worktree-admin.lock`
file covers complete add/prune/remove operations and calls that inspect or use
admin records. Task execution and unrelated repositories remain independent.
Acquisition waits up to 30 seconds. Never unlink the file to break contention.

## Recovery on Linux and Windows

Rust 1.89 provides the exclusive file lock. Idle owner death releases it. Before
launching Git the owner persists a pending state in the same file. Its length
records idle (0), pending (1), settled error (2) or settled success (3).
Only the supervisor publishes a result, after the entire Git tree settles.
The live caller acknowledges it under the lock. If the caller dies, a successor
can accept a settled success after checking native lock files and linked
worktree records. A missing supervisor result, unacknowledged error or suspect
metadata blocks mutation. No elapsed time, PID or pipe closure proves completion.

* Linux uses the workspace's rusty_libc on x86-64 and AArch64. A pre-exec
  child becomes a subreaper and retains the lock through the final wait.
  This requires prctl and close_range (Linux 5.9 or newer).
* Windows uses rusty_win32. The `mill-runner`, `rusty_orch` and `bbp` binaries
  call `rusty_worktree::dispatch_windows_supervisor()` first in `main` under
  `#[cfg(windows)]`. Each runs a fresh copy of itself as the supervisor.
  No companion executable is needed for installation. The child joins a
  private Job Object before launching Git and waits until it is the only
  active member. Cargo test harnesses supply their own main and use a
  separate test host.

External Git, repository replacement, power-loss durability and arbitrary
corruption are outside this protocol. Other operating systems lack descendant
supervision. The tests use disposable repositories and real Git, including
a killed owner during a clean filter, delayed descendant writes, idle restart,
interrupted settlement, sibling publication and independent repositories.
The confined shared-worktrees assertions are unchanged.

```sh
cargo test --locked -p rusty_worktree
cargo clippy --locked -p rusty_worktree --all-targets -- -D warnings
cargo test --locked -p rusty_bbp_host --test confined_harness \
  two_confined_tasks_share_one_object_store_but_not_their_worktrees \
  -- --ignored --exact --nocapture
```
