# rusty_wiki

A folder of markdown notes as a versioned store that can be mounted. The name is a placeholder.

```
rusty_wiki import <folder> <store.db>      # load or update the store; the folder is only read
rusty_wiki mount  <store.db> <mount point> # browse it until Enter; read-only without --write
rusty_wiki export <store.db> <folder>      # plain files back; nothing is overwritten
```

The store must not be inside the folder. Skipped and refused files are listed.

## Editing

`mount <store.db> <point> --write [--recovery <folder>] [--replay-drafts]` saves each edit as a new revision.
Unmount with Enter: ending the process another way leaves unsaved edits in a draft journal.

* A save that meets a change made elsewhere appears beside the page as `name (conflict, time).md`.
* Content the store cannot hold goes to the recovery folder, `<store.db>.recovery` by default.
  Conflict copies and recovery files are listed at unmount.
* Replaying is a step of its own, before mounting: what it saves stays even if the mount then
  fails, and what it could not save under its own name is still listed.
* Drafts an earlier mount left are never saved unasked: the next mount says where they are, and
  `--write --replay-drafts` saves them (as a conflict copy if the page changed meanwhile). Ask
  only if it is the store they were typed into: a file restored or recreated in place looks the
  same here. A moved or renamed store is not offered its old drafts.
* A store in the older format is upgraded when mounted for writing, with a copy written beside it.
* **`import` lets the folder win.** After editing through the mount, `export` before importing
  an older folder again, or its pages replace yours (the replaced versions stay in the history).

## ADRs

`--adr <project> --remind-me <program> [--adr-every <seconds>]` shows the project's
remind-me ADRs, read-only, under `reports/adr/<project>/`, fetched when the
mount opens and every 60 seconds.

`<program>` is run as `<program> export --template adr --project <p> --out <dir>`:
`rusty-remind-me` if its database is on this machine, or a script that fetches from the one that
holds it. Each project's last good copy is kept in its own `<store.db>.adr-<project>-<hash>.db`, so a mount
shows only the project it asked for. It shows when a fetch fails or looks incomplete: a file without
a remind-me seal matching its bytes, or an index that does not name exactly the other files, each
once, or names none.
`export` does not write ADRs out.

## The window

```bash
cargo build --release -p rusty_wiki --features ui,winfsp
rusty_wiki ui
```

Mounts and unmounts without the command line. Drop a `.db` store and the ADR fetch program on the
window, copy a project name and press **Paste**, pick the drive, press **Mount**. It runs `mount`
as a child and shows its output; closing the window unmounts. Until a mount is confirmed unmounted
(it exited successfully), no window starts another: check the drive and press **I checked: not
mounted**. One window mounts at a time. Settings are kept in `%APPDATA%\rusty_wiki\ui.json`; editing and draft replay are
not among them, so each mount starts read-only with drafts held. There is no typing into this window, and it shows one ADR
project at a time.

## The editor

```bash
cargo build --release -p rusty_wiki --features ui
rusty_wiki edit notes.db
```

A list of pages and the markdown source of the open one. The store must already exist: a missing,
empty or foreign file is refused, and so is a store in the older format 1, which the editor does not
upgrade (`mount --write` does, leaving a `.v1.bak` copy). **Ctrl+S** saves. A page changed by
something else since it was opened is not overwritten: the save is refused and your text stays, so
copy it before pressing **Reload**. Opening another page, reloading or closing with unsaved text asks
first. **Ctrl+A/C/X/V/Z/Y** work as usual, **Ctrl+Q** closes, and **Esc** hands the keyboard to the
list and buttons. There is no new or renamed page, no drag or word selection, and the list does not
refresh by itself. Characters the built-in font lacks do not draw.

At 796 logical pixels wide or more, the editor shows a read-only preview beside the source. Wheel
over the preview to scroll it independently. It follows unsaved edits, not the last saved revision.
Only the preview is limited to 64 KiB and 1,000 lines; larger pages still open and save normally.

This is a wiki-specific subset: one paragraph per nonblank line, `#` headings, `---` rules,
triple-backtick fences, flat bullet and numbered lists, single-line `> ` quotes, and simple,
non-nested `*italic*`, `**bold**` and inline code. It does not resolve links, images, tables or
HTML. It uses `rusty_ui` blocks, as does the mount window's literal log. Changes are parsed
synchronously outside paint. The preview reuses unchanged block layouts across edits and builds
only the viewport plus guard rows for glyph overhang on scroll. Width, scale and palette changes
invalidate the layout cache.

**Wheelhouse dependency:** #1799 delivered the design (`docs/projects/wheelhouse/MARKDOWN-EDITOR-TAB.md`),
not an editor tab. Its S4 preview calls for `nexus-editor`'s `MarkdownParser` and `BlockTree`.
The planned workspace restore (#1800) was superseded when Nexus moved to `Rusty-Mill/rusty_nexus`
(`changes/2026-12-15-nexus-moves-to-rusty-nexus.md`). Neither that dependency nor the S4 tab is
in this checkout. The wiki does not implement the Nexus interface or satisfy S4.

Run `cargo test -j1 -p rusty_wiki --features ui` for native tests. With the `wasm32-wasip1` Rust
target and Node with WASI installed, run `sh crates/apps/rusty_wiki/tests/rich-wasi.sh` from the
repository root. Both run the same CPU pixel goldens for the preview and mount log; WASI builds
only the pure views, not the window or store.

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
