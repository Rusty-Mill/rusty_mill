# rusty_vmd_files: confinement and revision-token design

Status: **proposal, docs only.** Nothing here is implemented or approved. The
writable adapter (PR 2288) is held and is not part of this change. API
implementation, Windows work and writable mounts each need their own approval.
Cards: #1589 (parent), #1785 (confinement). Source inspection and disposable
fixtures only; no exploit reproduction, live store, mount or deployment.

## 1. Problem

1. **Confinement.** A write or directory listing can be raced by a local process
   that swaps a directory for a symlink between the check and the use. Reads and
   `create_dir_all` are already confined (`rusty_confined_fs`); the atomic
   replace (`rusty_atomic_file`) and the directory walk are not.
2. **Revision token.** The adapter's token is a content hash. After A -> B -> A a
   token taken at the first A is valid again, so it cannot detect a stale base.
   `MemStore` uses a per-path counter and does reject it; the stores disagree.

## 2. Guarantees, stated per platform

| Guarantee | Linux (proposed) | Windows / other (today, and until separately approved) |
|---|---|---|
| Symlink already in the tree is refused | yes | yes (`symlink_metadata` check) |
| Directory swapped for a symlink mid-operation | stopped (descriptor walk, `O_NOFOLLOW`) | **not stopped** (check-then-use window) |
| Replace is atomic, temp and target in one directory | yes | yes |
| Safe against a hostile local writer in the tree | yes | **no** |

Docs must say "race-free on Linux, checked-only elsewhere", never an unqualified
confinement claim. The Windows mount target (D25, WinFsp) therefore gets the
checked-only guarantee until a handle-relative implementation (`NtCreateFile`
with a `RootDirectory` handle) is separately approved. Directories that
untrusted local users can write must not back a store on Windows.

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
  serves temp and target, so no path is resolved twice.
- `list` (Linux): open each directory with `O_DIRECTORY|O_NOFOLLOW` relative to
  its parent descriptor, read with `getdents64`, never follow a symlink. The
  depth cap and `reports`/staging-name filters stay in the adapter.
- The adapter would drop `rusty_atomic_file`; that crate is untouched.

**For approval:** the two public functions (new API on a foundation crate), and
the Linux-only scope. Rejected: a private walker in the adapter (duplicates the
crate's job); `openat2(RESOLVE_BENEATH)` (kernel-version dependency, same two
entry points needed).

## 4. ETag versus durable revision

- **Content ETag:** a hash of the bytes. Equal bytes give equal tokens. It
  detects "the content changed" and cannot tell A -> B -> A from "no change".
- **Durable revision:** an identity that is never reused for a path (a counter or
  generation). A token from the first A is stale after B. This is the strict
  stale-revision guarantee, and `MemStore` provides it.

A generation stored beside each file cannot be updated atomically with the
file, so a crash can leave data and generation disagreeing; fixing that needs a
journal or xattrs. A store that can commit data and generation in one
transaction (`MemStore`, the planned SQLite adapter) is the right home.

Recommendation: `FileStore` is **content-only**. Its `Rev.id` is documented as an
ETag, equal bytes are an equal revision, and compare-and-set is "write only if
the bytes are unchanged". No trait signature change. A `strict_revisions()`
capability on `DocStore` is possible but not proposed until a second call site
needs it.

### Who must reject the content-only adapter

| Client | Content-only `FileStore` allowed? |
|---|---|
| Read-only views, reports, caches, ETag-based HTTP-style freshness | yes |
| Single-user editing where a changed-bytes check is enough | yes, documented |
| Writable mount under the strict stale-revision contract | **must reject** |
| Any multi-writer or sync flow that relies on "my token proves nobody wrote in between" | **must reject** |
| Merge or conflict-resolution logic that treats equal tokens as equal history | **must reject** |

Such clients require a durable-revision store (`MemStore` now, SQLite later).
Until a capability flag exists, the rule is documentary: the writable mount
(#1590) is built on a durable store only.

## 5. Fixtures (disposable temp dirs and `MemStore` only)

- **A -> B -> A.** Write A (token t1), write B, write A. A write with base t1:
  `FileStore` succeeds (content-only, pinned as intended); `MemStore` returns
  `Conflict`. One shared body, two expected outcomes, so the difference lives in
  code.
- A symlinked directory and a symlinked leaf are refused by `replace` and
  skipped by `list` (ordinary fixtures, no timing races).
- `replace` leaves no staging file on failure and keeps the target intact.
- A staging name left by a crash is not listed.

## 6. Sequence (each step separately approved)

1. Approve this note: the API, the Linux-only scope and the content-only rule.
2. `rusty_confined_fs::{replace, list}` with their own tests (card #1785).
3. Switch the held adapter over, add the A -> B -> A fixture, update docs.
4. Windows handle-relative implementation: separate card and approval.
5. Writable mount (#1590): separate approval, on a durable-revision store.
