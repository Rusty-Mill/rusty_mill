# rusty_wiki

A folder of markdown notes as a versioned store that can be mounted. The name is a placeholder.

```
rusty_wiki import <folder> <store.db>      # load or update the store; the folder is only read
rusty_wiki mount  <store.db> <mount point> # browse it until Enter; read-only without --write
rusty_wiki export <store.db> <folder>      # plain files back; nothing is overwritten
```

The store must not be inside the folder. Skipped and refused files are listed.

## Editing

`mount <store.db> <point> --write [--recovery <folder>]` saves each edit as a new revision.
Unmount with Enter: ending the process another way loses what programs still have open (drafts
already journaled are saved by the next `--write` mount).

* A save that meets a change made elsewhere appears beside the page as `name (conflict, time).md`.
* Content the store cannot hold goes to the recovery folder, `<store.db>.recovery` by default.
* A store in the older format is upgraded before mounting, with a copy written beside it.
  Both are listed at unmount.
* **`import` lets the folder win.** After editing through the mount, `export` before importing
  an older folder again, or its pages replace yours (the replaced versions stay in the history).

## Windows

Mounting needs [WinFsp](https://github.com/winfsp/winfsp) (`winget install WinFsp.WinFsp`) and the
`winfsp` feature, off by default:

```
cargo install --path crates/apps/rusty_wiki --features winfsp
rusty_wiki import C:\notes C:\wiki\notes.db
rusty_wiki mount C:\wiki\notes.db X:
```

The mount point is a free drive letter or a folder that does not exist yet. A build with `winfsp`
is for your own use; distributing one waits on the licence question (`rusty_fuse` Q1036).

WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos.

Linux mounting is not wired up yet: use the `mount_vmd` example of `rusty_fuse_linux`.
`import` and `export` work everywhere.
