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
directory covers complete add/prune/remove operations and the library calls that
inspect or use worktree admin records. It is released on return, including Git
errors; task execution and unrelated repositories remain independent.

Acquisition waits at most 30 seconds. A crashed process can leave this directory;
it is never stolen or automatically removed. Recovery requires separately checking
that no participating operation remains before removing the abandoned lock. This
guard coordinates this library's callers only, not arbitrary external Git commands
or repository replacement. It adds no dependency or public API.

The regression uses child processes and real Git against disposable repositories.
It deliberately holds a sibling's incomplete `commondir` publication while a
removal is requested, then restores it before releasing administration. Other
controls cover every participating entry point, independent repositories, writes
during task execution, retained locks and Git errors. The existing confined
shared-worktrees acceptance retains both isolation and post-completion cleanup
assertions unchanged.

```sh
cargo test --locked -p rusty_worktree
cargo clippy --locked -p rusty_worktree --all-targets -- -D warnings
cargo test --locked -p rusty_bbp_host --test confined_harness \
  two_confined_tasks_share_one_object_store_but_not_their_worktrees \
  -- --ignored --exact --nocapture
```
