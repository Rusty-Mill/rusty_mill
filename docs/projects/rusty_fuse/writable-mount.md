# Writable mount of the virtualized markdown store (Mill Board #1795)

Status: design, 2026-12-14. Slice 1 (port and backend) is built; the rest waits on the gates
below. Start approved in D1108; backend D1096. Builds on [mount-port.md](mount-port.md)
§ Decisions 5 and design.md § Port. The implementation defaults here are not yet logged in
remind-me (project `rusty_fuse` is unregistered), so they have no D-number.

## What limits the design

| Fact | Evidence | Consequence |
|---|---|---|
| WinFsp's `Cleanup` and `Close` return nothing, so a failed close cannot be reported | [winfsp.h](https://github.com/winfsp/winfsp/blob/master/inc/winfsp/winfsp.h), comment on `Cleanup` | A save refused at close looks successful to the editor. Only `Write`, `SetFileSize`, `Flush`, `Rename` and delete checks can fail |
| `DocStore` has `list`, `read`, `write` (compare-and-set) and `history` only | `rusty_vmd/src/store.rs` | No delete or rename without a port change |
| `SqliteStore` opens only its exact table definition | `rusty_vmd_sqlite/src/lib.rs` | A delete marker is a schema migration |
| Document bodies are UTF-8 text | `rusty_vmd` `Document` | Other bytes cannot be saved |
| Names are case-sensitive on the mount | divergences.md WF-3 | `A.md` and `a.md` are two documents |
| Folders are implied by paths | mount-port.md § Port | The store holds no empty folder |

## Save and commit

A **draft** is the unsaved content of one document, in memory, shared by the handles open for
writing it. Its **base** is the head revision when the first of them opened.

- **A revision is committed** on `flush`, and when the last writing handle is released. Never per
  write call: one save is many writes.
- **No revision** when the content equals the base or the current head.
- **Compare-and-set** is on the base revision. mount-port.md speaks of an etag (the head hash);
  the revision id is at least as strict, since it also catches A to B to A. A store without
  history (`rusty_vmd_files`) derives the id from the content, and its compare-and-set is not
  atomic, so no guarantee is claimed there.
- **A conflict** is `Errno::Conflict` from `flush` (a sharing violation on Windows). The draft
  stays while a handle is open. After the last close it is kept in memory, listed by
  `WritableVmdFs::rejected`, and the path shows the head. It is lost when the mount process
  ends. What the user should see instead is the conflict question below.
- **The window covered is open to commit.** An editor that read a file earlier and opens it for
  writing after it changed takes the new head as base. History keeps the other version.

For the WinFsp adapter (not built): `flush` on `Flush` and on `Cleanup`, `release` on `Close`, so
that writes arriving between the two are still committed. When Windows sends such late writes is
**unverified**.

## How editors save

No editor has been traced against this mount. Which editor uses which pattern is **unverified**
except where a source is given.

| Pattern | Evidence | Maps to | Needs |
|---|---|---|---|
| Open, truncate, write, close | unverified | One revision: truncate and writes share a draft | Slice 2 |
| The same, with the truncate and the write on separate opens | unverified | Two revisions, one of them empty | Accept; revisit after traces |
| Write a temporary file, rename it over the document | [ReplaceFileW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew) does this and keeps the target's ACL and attributes; mount-port.md § Risks | One compare-and-set write of the temporary content to the target, base = the target's head when the temporary file was created | Slices 3 and 2 |
| Rename the document to a backup name, write a new file under the old name | Vim [`backupcopy`](https://vimhelp.org/options.txt.html#%27backupcopy%27) `no`, and `auto` may choose it | The new file continues the document's history. The renamed backup is a scratch file, never stored | Slices 3 and 2 |
| Explorer copy into the drive | unverified | A new document; over an existing one, a new revision. Non-text is refused | Slices 3 and 2 |
| Explorer delete | unverified | A delete in the store | Slice 4 |

Autosaving editors make a revision per autosave. That is accepted until traces show a problem.

## Create, delete, rename, mkdir

None is in slice 1. Proposed, waiting on the delete question:

- **Create.** A new file is held in memory first. It becomes a document when closed, unless its
  name marks it as an editor's scratch file (the list comes from the traces). Without delete, a
  stored scratch file could never be removed.
- **Delete.** A delete-marker revision, so the document can be recovered. History is never erased.
- **Rename or move.** The content moves to the new path; how history follows is settled in the
  slice 4 design, with the migration.
- **mkdir.** The folder lives in memory until a document is put in it, and is gone at unmount
  otherwise. `rmdir` removes only such a folder, since a folder with documents is not empty.

## Other behaviour

- **Reports** are read-only: opening one to write is `ReadOnly`, and they keep mode `0444`. The
  adapter must report them read-only so editors refuse early. Today the WinFsp adapter's
  volume-wide read-only ACL covers this; a writable adapter needs a per-file answer.
- **Non-UTF-8** content is refused with `Inval` at commit, and kept like a conflict. The store is
  not widened (mount-port.md: text only). A byte order mark is valid UTF-8 and is kept.
  UTF-16, which some Windows editors can save, is refused.
- **Case.** Names differing only in case stay distinct (WF-3). Export to a case-insensitive file
  tree can refuse them (`Error::PathAlias`).
- **Size.** A draft stops at 64 MiB (`FileTooLarge`).
- **History.** Every revision is kept by the store. Nothing on the mount shows it yet; how to
  reach it is the history question.

## Gates

| Gate | Before |
|---|---|
| Nano approves this scope | merging past slice 1 |
| The conflict question is answered | any adapter accepts a write |
| Editor save traces recorded on Windows (Notepad, VS Code, Vim, Explorer at least) | claiming an editor works, and fixing the scratch-name list |
| Migration approved, with the one-file question Q1008 decided | slice 4 |
| Each difference from NTFS entered in divergences.md with its test | the slice that introduces it |

## Slices

1. **Port and backend, existing documents** (built). `rusty_fuse::Writable` (`write`,
   `set_len`, `flush`), `Errno::Conflict` and `FileTooLarge`, `VmdFs::writable`, memfs writes,
   shared assertions on memfs, `MemStore` and SQLite. No adapter offers writes.
2. **WinFsp writes** for existing documents: `Write`, `SetFileSize`, `Overwrite`, `Flush`,
   `Cleanup`, a writable ACL with reports excluded, then the traces. This is adapter work, which
   card #1795 excludes (#1590). Until it lands nothing is written "through the mount".
3. **Create, rename-over and scratch files** in the port and backend (`create`, `rename`,
   `unlink` for unstored files), then their adapter callbacks.
4. **Delete, rename, move, mkdir** of documents: `DocStore` change and SQLite migration.
5. **History exposure**, as answered.
6. **Conflict presentation**, as answered. It can land with slice 2.

## Pending owner answers

Raised with card #1795; not yet logged, so they carry no Q-number: what a user sees when a save
is refused; whether documents can be deleted, renamed and moved; how older versions are reached;
and whether the Windows write adapter belongs to this card.
