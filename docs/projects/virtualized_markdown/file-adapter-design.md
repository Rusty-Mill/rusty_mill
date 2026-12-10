# rusty_vmd_files: confinement and revision-token design

Status: proposal for review (PR 2288). Design only: no code in this change, no
exploit reproduction, no live store, mount or deployment. Card #1785 tracks the
confinement work; card #1589 is the parent.

## 1. Problem

1. **Confinement.** `FileStore::write` and `list` can be raced by a local process
   that swaps a directory for a symlink between the check and the use. Today
   reads and `create_dir_all` are confined (`rusty_confined_fs`); the atomic
   replace (`rusty_atomic_file`) and the directory walk are not.
2. **Revision token.** `Rev.id` is the first 8 bytes of the content hash. After
   A -> B -> A a token taken at the first A is valid again, so compare-and-set
   cannot detect a stale base. `MemStore` uses a per-path counter and does
   reject it, so the two stores disagree.

## 2. Confinement (recommended)

Extend `rusty_confined_fs` (foundation, no new dependency; `rusty_libc` already
exposes `openat`, `getdents64`, `renameat2`, `fsync`, `unlinkat`):

```rust
pub fn replace(root: &Path, rel: &Path, bytes: &[u8]) -> io::Result<()>;
pub fn list(root: &Path, rel_dir: &Path) -> io::Result<Vec<Entry>>; // Entry { name, kind }
```

- `replace` (Linux): walk the parents by descriptor as the crate does now, create
  the staging file with `openat(dirfd, tmp, O_CREAT|O_EXCL|O_NOFOLLOW)`, write,
  `fsync`, `renameat2(dirfd, tmp, dirfd, name)`, `fsync(dirfd)`. Temp and target
  share one directory descriptor, so no path is resolved twice.
- `list` (Linux): open each directory with `O_DIRECTORY|O_NOFOLLOW` relative to its
  parent descriptor and read it with `getdents64`. It reports names and kinds;
  it never follows a symlink. The depth cap and the `reports` and staging
  filters stay in the adapter.
- `FileStore` then drops `rusty_atomic_file` and keeps no direct `std::fs` path
  walk. `rusty_atomic_file` is untouched.

**New public API for approval:** the two functions above, on a foundation crate
(its rust-version stays at or below its dependencies').
**Platform scope for approval:** the guarantee is exact on Linux only. Elsewhere
the crate already documents a checked fallback that stops a symlink already in
place but not a racing swap. Windows is the mount target (D25, WinFsp), so a
handle-relative implementation (`NtCreateFile` with a `RootDirectory` handle)
is a separate approval and a separate card. Until then the adapter's docs say
"race-free on Linux, checked-only elsewhere" instead of an unqualified guarantee.

Rejected: a new `rusty_vmd_files`-private walker (duplicates the crate's job);
`openat2(RESOLVE_BENEATH)` (newer-kernel dependency, and still needs the same two
entry points).

## 3. Revision token (recommended: content-only, stated plainly)

Options:

| | Content-only CAS | Durable generation |
|---|---|---|
| Stale-base protection | Detects any change, misses A -> B -> A | Strict |
| Storage | none | a generation next to each file |
| Crash safety | atomic replace is enough | two files cannot be updated atomically; needs a journal or xattrs |
| Fits | files on disk | SQLite adapter (one transaction) |

Recommendation: the file adapter is **content-only**. Its token is an ETag, and
`Rev::derived` and the adapter docs say so: "equal bytes are an equal revision".
Strict stale-revision protection is a property of stores that can update data and
generation atomically (`MemStore`, the planned SQLite adapter). Any writable mount
under the strict contract must sit on one of those, not on `FileStore`.

Contract change for approval: none to the trait signature. Optional, and not
recommended until a second call site needs it: a `strict_revisions()` capability
on `DocStore`.

## 4. Fixtures (disposable temp dirs and `MemStore` only)

- **A -> B -> A.** Write A (token t1), write B, write A. A write with base t1:
  `FileStore` succeeds (content-only, pinned as intended); `MemStore` returns
  `Conflict`. One shared test body, two expected outcomes, so the difference is
  documented in code.
- Symlinked directory and symlinked leaf are refused by `replace` and skipped by
  `list` (ordinary fixtures, no timing games).
- `replace` leaves no staging file on failure and keeps the target intact.
- A staging name left behind by a crash is not listed.

## 5. Sequence

1. Approve the API and the Linux-only scope (this note).
2. `rusty_confined_fs::{replace, list}` with its own tests (card #1785).
3. Switch `FileStore` over, add the A -> B -> A fixture, update docs and fragment.
4. Windows handle-relative implementation: separate card and approval.
