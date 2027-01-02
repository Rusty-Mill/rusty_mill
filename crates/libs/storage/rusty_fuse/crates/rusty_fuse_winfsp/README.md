# rusty_fuse_winfsp

Windows mount for a `rusty_fuse` backend, read-only or writable, served through the WinFsp driver
(Tier A, [ADR-0014](../../../../../../docs/adr/0014-winfsp-tier-a-driver.md)).

WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos,
<https://github.com/winfsp/winfsp>.

## Requirements

Install WinFsp yourself (`winget install WinFsp.WinFsp`); this workspace never
redistributes it. Without it, `mount_ro` returns `MountError::DriverMissing`.

## Use

`mount_ro(backend, "X:")` mounts on a free drive letter, or on a directory path that does
not exist yet. Dropping the returned `Mount` unmounts. `mount_rw` does the same for a
`rusty_fuse::Writable` backend.

## Read-only metadata caching

Caching is off by default. On `mount_ro`, `Filesystem::attr_ttl(id)` sets the
lifetime of information for an open handle. For a positive `GetSecurityByName`
answer the lifetime is the shortest of `attr_ttl(NodeId::ROOT)` and every
`Entry::ttl` along the path. A zero anywhere disables reuse. Opening a path
still resolves it afresh. Errors, data and writable mounts are not cached by
this adapter. A paged directory listing keeps its existing per-open snapshot.

For early invalidation, record a monotonic `Instant` **after** each external
change becomes visible. Have `attr_ttl` return the smaller of the configured
TTL and the time since that event, for example:

```rust,ignore
fn attr_ttl(&self, _id: NodeId) -> Ttl {
    let changed = *self.last_change.lock().expect("watch clock");
    Ttl(changed.map_or(self.ttl, |at: Instant| self.ttl.min(at.elapsed())))
}
```

Keep that timestamp across calls, including for the root. On the next query,
any reply whose lookup began before the event is too old, even if the lookup
finished after it. This also works for multiple mounts. Without a watch,
constant TTLs permit stale replies until expiry. The adapter does not start a
watch or send Windows change notifications. WinFsp's own volume-wide timeouts
stay zero so they cannot mask revocation or override shorter leases.

On an approved Windows test host with the driver, the opt-in check is
`cargo test -p rusty_fuse_winfsp --features winfsp --lib watch_event_refreshes_metadata_through_winfsp -- --ignored`.

## Mount a virtualized markdown store

The `mount_vmd` example serves a SQLite document store (`rusty_vmd_sqlite`), and optionally a
report database under `reports/`, through `rusty_fuse_vmd`, until Enter is pressed:

```
cargo run -p rusty_fuse_winfsp --features winfsp --example mount_vmd -- documents.db X: --reports reports.db
```

A report that cannot render yet is listed with size 0, and opening it fails.

Both databases are opened read-only and must stay in rollback-journal mode while mounted: if
another program switches one to WAL during the open, sidecar files can be created. A file that
is missing, empty, in WAL mode, left with a hot journal or not already a store of its kind is
refused and not touched. Without `--write` nothing can be written through the mount. Another
process may keep writing the store: a read sees its last commit, and one that meets a commit in
progress waits up to five seconds, then fails.

### Writing

Add `--write` (and optionally `--recovery <folder>`, default `documents.db.recovery`). Documents
can be edited, created, deleted and renamed; reports cannot. A database in the older format is
upgraded, after a copy of it is written to `documents.db.v1.bak`, and older builds then refuse it:
close other programs using the store first. The upgrade happens when the database is opened for
writing, before the mount is attempted, so a mount that fails (drive letter taken, WinFsp missing)
does not mean the store is unchanged. A save that meets a change made elsewhere appears
beside the document as `name (conflict, time).md`; content that is not text goes to the recovery
folder. Unmount with Enter: ending the process another way loses what programs still have open. Content
that could be written nowhere, not even to the recovery folder, is named and makes the exit status
a failure; a conflict copy or a recovery file does not.
Older and deleted versions are read and restored with the `vmd_history` example of
`rusty_vmd_sqlite`. See [writable-mount.md](../../../../../../docs/projects/rusty_fuse/writable-mount.md).

Symlinks, names Windows cannot spell, and names Windows would read as another name (a trailing
dot or space, a bare device name such as `NUL` or `CON`) are not listed; `Mount::skipped` says
which.

Names are case-sensitive, unlike NTFS: the owner's decision (2026-12-13).

Differences from NTFS and from the port are listed in
[divergences.md](../../../../../../docs/projects/rusty_fuse/divergences.md).

### Getting your notes in and out

The [`rusty_wiki`](../../../../../apps/rusty_wiki/README.md) app copies a folder of `.md` files into
the store, and back out as plain files. Close the mount first.

```
cargo run -p rusty_wiki -- import <folder> <documents.db>
cargo run -p rusty_wiki -- export <documents.db> <folder>
```

- **import** creates `documents.db` if it is missing and refuses a file that is not a store. Run it
  again and only changed files are stored, one new revision each; the folder wins, and the replaced
  version stays in the history. Documents not in the folder are left alone, and the folder is only read.
- **export** writes the newest version of every document, byte for byte. A file already there with
  other content is never overwritten and nothing is deleted; it is listed and the rest is exported.
- The database must not be inside the notes folder or be one of its files (checked after resolving links and `..`); both commands refuse that before touching anything.
- Not `.md` files, links and a top-level `reports` folder are skipped and listed. Files that are not
  UTF-8, are over 64 MiB or have a name the store cannot hold are refused and listed, and the exit
  status is then a failure. The last line counts imported, unchanged, skipped and refused.

## Tests

`cargo test -p rusty_fuse_winfsp --features winfsp -- --nocapture`. The mount tests print `SKIPPED` on a
machine without WinFsp.
