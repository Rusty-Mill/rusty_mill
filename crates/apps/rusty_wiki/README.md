# rusty_wiki

A folder of markdown notes as a versioned store that can be mounted. The name is a placeholder.

```
rusty_wiki import <folder> <store.db>      # load or update the store; the folder is only read
rusty_wiki mount  <store.db> <mount point> # browse it read-only until Enter
rusty_wiki export <store.db> <folder>      # plain files back; nothing is overwritten
```

To change a page, edit the folder and `import` again with the mount closed. The store must not
be inside the folder. Skipped and refused files are listed.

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
