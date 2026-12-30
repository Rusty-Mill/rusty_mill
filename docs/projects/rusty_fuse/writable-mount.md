# Writable mount of the virtualized markdown store (Mill Board #1795)

Status: built, 2026-12-14. Start approved in D1108; backend D1096. The owner's answers are D1109
(refused saves), D1110 (delete, rename, move), D1111 (older versions) and D1112 (Windows writing).
Builds on [mount-port.md](mount-port.md) § Decisions 5 and design.md § Port. The implementation
defaults here are not logged in remind-me (project `rusty_fuse` is unregistered), so they have no
D-number.

## What limits the design

| Fact | Evidence | Consequence |
|---|---|---|
| WinFsp's `Cleanup` and `Close` return nothing, so a failed close cannot be reported | [winfsp.h](https://github.com/winfsp/winfsp/blob/master/inc/winfsp/winfsp.h), comment on `Cleanup` | A save refused at close looks successful to the program. Only `Write`, `SetFileSize`, `Flush`, `Rename` and delete checks can fail |
| WinFsp sends `Close` after the program's close has returned | observed: an untouched new file was not stored until later | The adapter commits at `Cleanup` and releases at `Close` |
| Document bodies are UTF-8 text | `rusty_vmd` `Document` | Other bytes cannot be stored |
| Names are case-sensitive on the mount | divergences.md WF-3 | `A.md` and `a.md` are two documents |
| Folders are implied by paths | mount-port.md § Port | The store holds no empty folder |

## Save and commit

A **draft** is the unsaved content of one document, in memory, shared by the handles open for
writing it. Its **base** is the head revision when the first of them opened.

- **A revision is committed** on `flush`, on `Cleanup` (`Writable::finish`) and when the last
  writing handle is released. Never per write call: one save is many writes.
- **No revision** when the content equals the base or the current head.
- **Emptied, then written.** A program that saves by truncating in one open and writing in another
  (PowerShell `Set-Content` does) would leave an empty revision each time. A stored file that is
  emptied and closed therefore waits two seconds for a write to follow. Then, or on a flush, a
  rename or delete, the next look at the tree, or unmount, the empty state is stored as it is. Until
  then the mount shows it empty and the store still has the old content, so a program that kills the
  mount in that moment loses the truncation, never the content.
- **Compare-and-set** is on the base revision. It is at least as strict as mount-port.md's etag,
  since it also catches A to B to A. `rusty_vmd_files` has neither history nor an atomic
  compare-and-set, so nothing here is claimed for it.
- **The window covered is open to commit.** A program that read a file earlier and opens it for
  writing after it changed takes the new head as base. History keeps the other version.

## A save the store refuses (D1109)

- A stale base: the content is written beside the document as `name (conflict, time).ext`, the
  time in UTC. One copy per draft; later refusals add revisions to it. A flush or rename answers
  with a sharing violation.
- Content that is not UTF-8, over the store's limits, or a copy the store refuses: a new file in
  the recovery folder, never over an existing one. If that fails too it stays in memory and is
  lost when the process ends.
- Content that could be written nowhere makes `mount_vmd` exit with failure at unmount, naming it;
  a conflict copy or a recovery file is durable and not a failure.
- Either way the path goes back to showing the store, and a new open starts from it.
- Card #1960: a close cannot report a refused save, so a writable mount lists a read-only
  `reports/mount-health.md` once it has refused a save, holds a conflict copy or has a file in the
  recovery folder (a clean drive shows nothing extra). It names the refused saves since the mount
  began, the conflict copies in the store and the recovery files. A conflict copy is recognised by
  its name (origin = the path without the label); a copy of a copy is made beside the original, so
  copies never chain. `mount_vmd` prints an alert at unmount when any save was refused.

## Editors' save patterns

The patterns are exercised through a real mount by `rusty_fuse_winfsp/tests/write.rs`, with the
Win32 calls, PowerShell 7 and `cmd`. **No editor has been run against the mount.** Which editor
uses which pattern is **unverified** except where a source is given.

| Pattern | Evidence | What happens |
|---|---|---|
| Open, truncate, write, close | unverified | One revision |
| The same, with the truncate and the write on separate opens | PowerShell `Set-Content`, measured | Two revisions, the first empty |
| Write a temporary file, rename it over the document | [ReplaceFileW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew); mount-port.md § Risks | One compare-and-set write to the document, based on it as it was when the temporary file was made beside it |
| Rename the document to a backup name, write the name anew | Vim [`backupcopy`](https://vimhelp.org/options.txt.html#%27backupcopy%27) `no`, and `auto` may choose it | The document is only hidden while it has a scratch name, so the new file continues its history |
| Autosave | unverified | A revision per save |

**Scratch names** (`~$*`, `.~*`, `*.tmp`, `*~`, `.*.swp`, `.*.swo`, `.*.swx`, `4913`, any case)
are never stored when new. What is still in memory at unmount goes to the recovery folder, in case
a name was matched wrongly. The list is **not checked against editor traces**; a temporary file
with another name is stored as a document until it is renamed or deleted.

## Delete, rename, move, folders (D1110)

- **Delete** adds a deletion revision: the document is no longer listed or read, and every earlier
  revision stays. A new file of the name continues the numbering. It deletes the head as it is at
  that moment, so a version written elsewhere since the program looked goes too, into history.
- **Rename or move** is one atomic step in the store: the content arrives at the new path and the
  old path gets a deletion revision that names where it went. A folder moves all its documents at
  once. History stays at the path it was written under.
- **Folders.** A folder made, or left, with no document in it lasts until unmount.
- **Reports** are read-only: they cannot be written, deleted, renamed or renamed onto.

### The one database change

`SqliteStore` format 2 adds `deleted` and `moved` to `doc_rev`. A read-write open moves a format 1
database, in one transaction, after copying it to `<database>.v1.bak`; it stops if another file is
already there. The `mount_vmd --write` example opens the store for writing before it tries to
mount, so a failed mount (drive letter taken, WinFsp missing) can follow an upgrade already made.
A read-only open reads both formats and changes nothing. Older builds refuse a
format 2 database, so close every program using a store before the first writable open. Q1008
(one file or two) stays open; merging the files later is a second migration.

## Older versions (D1111)

Nothing extra appears in the drive. The `vmd_history` example of `rusty_vmd_sqlite` works on the
database file:

```
cargo run -p rusty_vmd_sqlite --example vmd_history -- deleted documents.db
cargo run -p rusty_vmd_sqlite --example vmd_history -- log documents.db notes/a.md
cargo run -p rusty_vmd_sqlite --example vmd_history -- show documents.db notes/a.md 2
cargo run -p rusty_vmd_sqlite --example vmd_history -- restore documents.db notes/a.md 2 --to notes/a-old.md
```

`deleted` lists deleted and moved-away paths with the revision to restore. `log`, `show` and
`deleted` open the database read-only. `restore` adds a new revision, by compare-and-set, and never
replaces a document: a taken path is refused, so restore under another name. To roll a live
document back, restore it aside and save that content over it. `restore` is a read-write open, so
it upgrades a format 1 database as above.

## Other behaviour

- **Case.** Names differing only in case stay distinct (WF-3). Export to a case-insensitive file
  tree can refuse them (`Error::PathAlias`).
- **Size.** A draft stops at 64 MiB (`FileTooLarge`). A file that would pass it is refused whole,
  never stored cut short: the program gets the error, the stored file is as it was, and what fitted
  goes to the recovery folder.
- **Byte order mark.** Valid UTF-8 and kept. UTF-16, which some Windows editors can save, is
  refused.

Every difference from NTFS is in [divergences.md](divergences.md) with its test.

## Getting notes in and out

`rusty_wiki import` / `export` (`crates/apps/rusty_wiki`) imports a folder of `.md` files into the store and
exports it back as plain files, with `rusty_vmd`'s transfer rule: an exported file that differs is
never overwritten, and nothing is deleted. A changed file on re-import becomes a new revision, so
the replaced version stays in history. Usage and limits:
[rusty_fuse_winfsp README](../../../crates/libs/storage/rusty_fuse/crates/rusty_fuse_winfsp/README.md#getting-your-notes-in-and-out).

## Not built

- A macOS adapter; `MemFs` takes writes but not delete, rename or mkdir. The Linux adapter
  (`rusty_fuse_linux`, card #1888) takes the same writes; differences: a refused save is reported to
  `close(2)` and `fsync(2)` as `EBUSY`, and mode, owner and time changes are accepted and ignored.
- Traces of real editors (Notepad, VS Code, Vim, Office, Explorer), which would settle the table
  above and the scratch-name list.
- Journal syncs: the draft journal below survives the process being killed, not a power loss.
- A durable home for union-mount staged files (`rusty_fuse_union`). They are held in memory (16 MiB
  cap, `stage.rs`) until placed, and `Writable::flush` and `finish` return Ok for them (`write.rs`), so
  `close(2)` succeeds. **Today the content is lost on a crash, and on unmount**: `Mount::unmount` in
  `rusty_fuse_linux` detaches without checking staged files, and no host calls the drain. Desired
  policy, D1241 (answers Q1052): `flush` and `finish` keep returning Ok, there is no journal, and
  unmount drains or refuses. `UnionFs::drain` (PR #2587) is a separate, merged piece; the host
  integration that makes unmount call it or refuse is **not built**, so this note does not describe
  drain or refuse as behaviour.

## Draft journal (card #1954)

`WritableVmdFs::with_journal(dir)` (opt in; both `mount_vmd --write` examples use
`<recovery>.journal`, beside the recovery folder so the health report does not list it) keeps one file per unsaved draft: its path, base and content, then each
write and truncation appended. Saving, a conflict copy, a recovery file or a delete removes it.
A killed mount leaves it, and `recover_drafts()` at the next start saves each through the
ordinary save: a revision if the base is still the head, else a conflict copy (D1109). Choices:

- **Plain files, not a table.** The acceptance rule is no third database file. A table in the docs
  database is a format 3 change that older builds refuse and the exact-schema check rejects, so
  it waits for an owner ruling; the journal sits behind `with_journal` and can move there.
- **Locked while live.** A journal is held under an exclusive file lock by the mount that wrote
  it, so a second mount never replays a live one.
- **Not journaled:** scratch names (editor swap files), which are never stored.
- **Emptied, then killed:** replays as nothing, as without the journal: the store keeps the content.
- **A refused size** is remembered, so a cut-short draft goes to the recovery folder, not the store.
- **Written nowhere** (store and recovery folder both failed): the journal is the last copy. The mount keeps it locked until the process ends and leaves it for the next start. A later successful save of that path, or deleting it, removes the journal. A rename does not, so the next start may make a conflict copy of what the old path held. After a crash, nothing remembers a save or delete made before it, so the journal replays.
- A record the kill cut short is ignored; records are appended unsynced.
