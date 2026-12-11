# rusty_vmd_files: confinement and revision-token design

Status: **proposal, docs only.** Merging this note records a proposal. It does
not approve any API, implementation, Windows work, serialization mechanism or
writable mount; each is a separate approval (section 7). The writable adapter
(PR 2288) is held and is not part of this change. Cards: #1589 (parent), #1785
(confinement). Source inspection and disposable fixtures only; no exploit
reproduction, live store, driver, mount or deployment.

## 1. Problem

1. **Confinement.** A write or directory listing can be raced by a local process
   that swaps a directory for a symlink between the check and the use. Reads and
   `create_dir_all` are already confined (`rusty_confined_fs`); the atomic
   replace (`rusty_atomic_file`) and the directory walk are not.
2. **Revision token.** The adapter's token is a content hash. After A -> B -> A a
   token taken at the first A is valid again, so it cannot detect a stale base.
3. **Concurrency.** Compare-and-set, as built, reads, compares, then replaces.
   Nothing makes those steps one atomic action (section 5).

## 2. The confinement guarantee, narrowed

**Proposed guarantee (Linux only):** every component of a path below the store
root is opened relative to its parent's directory descriptor with `O_NOFOLLOW`,
so a symlink placed at any component, before or during the operation, is refused
instead of followed. A path therefore cannot be redirected out of the root
*through a symlink*. That is the whole claim.

**Assumptions (what the guarantee depends on):**

- The root is trusted: chosen by the operator, resolved once when opened, and
  may itself be a symlink. It is not re-validated afterwards.
- The root and its directories are owned by the account running the store. Other
  accounts do not have write access to the tree, or, if they do, the weaker
  reading below applies.
- No untrusted mount points or bind mounts inside the tree. `O_NOFOLLOW` does not
  stop a mount; stopping one needs a separate mechanism (for example
  `RESOLVE_NO_XDEV`) that is not proposed here.
- Hard links are not addressed. A hard link inside the tree to a file outside it
  is a regular file and would be read as one.
- Same-account processes are trusted; they can do anything the store can.

**If another account can write inside the tree,** the guarantee is only that it
cannot redirect through a symlink. It can still create, delete, rename and
change files and directories, so content, listing results and timing are not
protected, and listing is a point-in-time scan, not a snapshot.

| | Linux (proposed) | Windows / other (today, until separately approved) |
|---|---|---|
| A symlink already in the tree is refused | yes | yes (`symlink_metadata` check) |
| A symlink swapped in during an operation is refused | yes | **no** (check-then-use window) |
| Mounts, hard links, other-account content changes | **not addressed** | **not addressed** |

Docs and API comments must use this wording, not "race-free" or "safe against a
hostile local writer". The Windows mount target (D25, WinFsp) keeps the
checked-only column until a handle-relative implementation (`NtCreateFile` with a
`RootDirectory` handle) is separately approved.

## 3. Confinement proposal

Extend `rusty_confined_fs` (foundation; `rusty_libc` already has `openat`,
`getdents64`, `renameat2`, `fsync`, `unlinkat`):

```rust
pub fn replace(root: &Path, rel: &Path, bytes: &[u8]) -> io::Result<()>;
pub fn list(root: &Path, rel_dir: &Path) -> io::Result<Vec<Entry>>; // Entry { name, kind }
```

- `replace` (Linux): walk parents by descriptor, create the staging file with
  `openat(dirfd, tmp, O_CREAT|O_EXCL|O_NOFOLLOW)`, write, `fsync`,
  `renameat2(dirfd, tmp, dirfd, name)`, `fsync(dirfd)`. One directory descriptor
  serves temp and target.
- `list` (Linux): open each directory with `O_DIRECTORY|O_NOFOLLOW` relative to
  its parent descriptor, read with `getdents64`, never follow a symlink. The
  depth cap and `reports`/staging-name filters stay in the adapter.
- The adapter would drop `rusty_atomic_file`; that crate is untouched.

Rejected: a private walker in the adapter (duplicates the crate's job);
`openat2(RESOLVE_BENEATH)` (kernel-version dependency; same two entry points
needed).

## 4. Three levels of revision identity

| Level | Meaning | Provided by |
|---|---|---|
| **Content ETag** | Hash of the bytes. Equal bytes, equal token. Cannot tell A -> B -> A from "no change". | `FileStore` (proposed, explicit) |
| **Non-reusing revision** | An identity never reused for a path *within a process lifetime*. A token from the first A is stale after B. | `MemStore`: an in-process per-path counter |
| **Restart-durable revision** | Non-reusing and survives restart and crash. | None yet; the planned SQLite adapter, which can commit data and revision in one transaction |

`MemStore`'s counter restarts at its initial value with the process, so it is
**not durable**: a token from before a restart can collide with a new
revision. A generation stored beside each file has the same crash problem in
reverse (data and generation cannot be updated atomically), so files need a
journal or xattrs to reach the third level; that is out of scope here.

Recommendation: `FileStore` is **content-only**. Its `Rev.id` is documented as an
ETag; equal bytes are an equal revision. No trait signature change. A
`strict_revisions()` capability on `DocStore` is possible but not proposed until
a second call site needs it.

### Who must reject the content-only adapter

| Client | Content-only `FileStore` allowed? |
|---|---|
| Read-only views, reports, caches, ETag freshness | yes |
| Single-user editing where a changed-bytes check is enough | yes, documented |
| Writable mount under the strict stale-revision contract | **must reject**; needs a restart-durable store |
| Multi-writer or sync flow relying on "my token proves nobody wrote in between" | **must reject** |
| Merge or conflict logic that treats equal tokens as equal history | **must reject** |

`MemStore` satisfies the strict contract only inside one process; it is the
reference and test store, not a home for a writable mount. Until a capability
flag exists the rule is documentary: the writable mount (#1590) is built on a
restart-durable store only.

## 5. Is the precondition serialized? No, as proposed

The content precondition and the replace are **not** serialized against
concurrent writers. Atomic publication (rename) guarantees a reader sees the old
file or the new file, never a torn one. It does not make "check base, then
publish" one step: two writers can both pass the check against the same base and
both publish, and the last rename wins; the other's update is lost without an
error. External editors that never call the store are not covered by any
mechanism a store could add.

So the adapter is a **stale-editor guard** (catches "the file changed since I
read it"), not a **concurrency guard**. Its documented model is a single writer
at a time. Serializing options, all for separate approval and none proposed
now: an in-process lock per store (covers this process only); an advisory lock
file in the root (`flock`, `LockFileEx`) covering cooperating writers only; or
moving writes to a store with transactions (SQLite).

## 6. Fixtures (disposable temp dirs and `MemStore` only)

- **A -> B -> A.** Write A (token t1), write B, write A. A write with base t1:
  `FileStore` succeeds (content-only, pinned as intended); `MemStore` returns
  `Conflict`. One shared body, two expected outcomes.
- **Documented non-serialization.** Two writes made from the same base, run
  one after the other in a test, show the second is accepted only when bytes
  match and rejected otherwise; the test comment states that it does not model
  concurrent interleaving.
- A symlinked directory and a symlinked leaf are refused by `replace` and
  skipped by `list` (ordinary fixtures, no timing races).
- `replace` leaves no staging file on failure and keeps the target intact.
- A staging name left by a crash is not listed.

## 7. Approvals, each separate, none implied by merging this note

1. The `rusty_confined_fs::{replace, list}` API and the Linux-only scope.
2. The implementation (card #1785).
3. Switching the held adapter (#2288) to it.
4. Any serialization mechanism (section 5).
5. A Windows handle-relative implementation.
6. A writable mount (#1590), on a restart-durable store.
