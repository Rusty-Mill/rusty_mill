# Wheelhouse: Markdown editor tab (design note, card #1799)

Design only. No code starts until Nano approves this note. Facts were read from the repo on
2026-12-14 (`nexus-editor`, `nexus-storage`, `rusty_vmd`, `rusty_term::gui::tab`).

## What it is

A pixel-drawn Wheelhouse tab that edits markdown documents, with a live preview beside the
source. Slice one is a plain-text editor plus preview. Rich-text (WYSIWYG) editing is a later
phase, because typing, selection, wrapping and IME are the hard part, and they are the same
hard part in both modes: solve them once on plain text first.

Wheelhouse owns no data (README). The tab edits documents held by a store beneath it and
keeps only the open buffer. Out of scope: WYSIWYG, collaboration, plugins, AI features,
database views, and replacing the Nexus TypeScript shell.

## Finding that shapes the plan

Nexus's editor *engine* is already Rust. `nexus-editor` (7.3k lines) holds the block tree,
annotations, transactions, undo tree and a comrak-based markdown parser/serializer. What is
TypeScript is the shell (`crates/apps/nexus/shell`, React and CodeMirror 6), which only draws
and sends keystrokes. So "rebuild the editor in Rust" means a new drawing layer and input
handling in Wheelhouse. The engine is reused, not rewritten.

## Which Nexus crates the tab reuses

| Crate | Use | Phase |
| --- | --- | --- |
| `nexus-editor` | `MarkdownParser` for the preview (text to `BlockTree`). Later `BlockTree`, `Transaction`, `UndoTree` as the WYSIWYG model. | Preview: 1. Model: 3 |
| `nexus-formats` | Pulled in by `nexus-editor`; no direct use. | Transitive |
| `nexus-kernel`, `nexus-plugins`, `nexus-types` | Transitive dependencies of `nexus-editor`. The tab does not start the kernel. | Transitive |
| `nexus-storage` | Not used. It is files-are-truth with no storage trait (assessment, #1589). Documents come from the DocStore port instead. | No |

All of these are frozen (`FROZEN.md`: 41 crates in `exclude`). The tab needs only the
`nexus-editor` closure (`nexus-editor`, `nexus-formats`, `nexus-kernel`, `nexus-plugins`,
`nexus-plugin-api`, `nexus-types`), so the unfreeze in #1800 can be partial. Phase 1 is
blocked on that, or on the fallback in Q-ME2.

**Seam choice.** The Nexus core also exposes the engine as `com.nexus.editor` JSON IPC
through the kernel (`core_plugin.rs`). Recommendation: call the engine as a library, not
through the kernel. In-process Rust calls need no kernel, no JSON and no capability
plumbing, and the kernel adds nothing a single-user local tab needs. If Nano wants plugins
in the editor later, the kernel can be added behind the same tab without changing it.

## How it reaches the DocStore

The tab depends only on the `rusty_vmd` port (#1589), never on an adapter:

- Open: `DocStore::list(prefix)` for the picker, `read(path, None)` for the body and its
  `Rev`.
- Save: `write(path, body, base = Some(rev.id), now)`. Compare-and-set: `Error::Conflict`
  means someone else wrote first. The tab keeps the user's buffer, shows the conflict, and
  offers reload or overwrite-on-top-of-new-head. It never overwrites silently.
- Dirty state is `buffer != last saved body`; the revision hash is the etag.
- History view (later): `history(path)` and `read(path, Some(ts))`.
- Reports (compiled views) are `Vmd::open`; the tab shows them read-only. Only authored
  `Document`s are editable.

The port's contract is compare-and-set, but the files adapter does not enforce it across
writers: `FileStore::write` checks the head and then publishes as separate steps, so two
writers can both pass and the last one wins (`rusty_vmd_files` module docs). The tab and the
mount (#1795) are two such writers. So a **shared writer is a prerequisite for writable
operation**: either one process owns all writes (the mount or a daemon serialises them), or
a store with durable revisions and a real atomic check (the SQLite adapter) is the one the
tab saves to. Conflict protection is not claimed until then (Q-ME5). Write gating (who may save
which path, confirms) follows #1798, the same gates; this note adds none. Until #1798
lands the tab is read-only, as the Mill Board tab was.

## Editor widget plan

New module in Wheelhouse (not in `rusty_term::gui`, which holds no app code). It implements
`ExternalTab` (`gui/tab.rs`). Pure view-model code with no pixels and no I/O, in the style of
`lel_tab.rs`: events in, view model and store requests out, so most of it is unit-testable.

1. **Buffer.** A line-vector text buffer with byte-offset cursor and selection, and an edit
   log of `{range, inserted, removed}` for undo/redo. No rope dependency until a measured
   document needs it (no abstraction before two call sites). Single cursor.
2. **Layout.** Soft wrap by pixel width using the existing `font.rs`/`text.rs` metrics
   (`width`, `fit`). Only visible lines are shaped and drawn (virtualised), so size of the
   document does not cost per frame.
3. **Input.** Keyboard editing, arrows, Home/End, word and line moves, shift-select,
   copy/cut/paste, undo/redo, mouse click and drag select, wheel scroll.
4. **Preview.** Parse the buffer with `MarkdownParser` (debounced, off the paint path) and
   draw blocks in pixel chrome: headings, paragraphs, lists, code, quotes, rules. Scroll
   sync is deferred: the parser returns a `BlockTree` with no source positions (comrak
   positions are dropped, frontmatter is stripped, lists expand to several blocks), so there
   is no block-to-line map. S4 ships preview with independent scroll; sync needs a mapping
   strategy or an owner-approved Nexus change (Q-ME6). Status is never colour alone (D7, D26).
5. **Chrome.** Document picker, dirty and conflict states, save key. Fixed surface and text
   tokens, accent from the terminal theme, per the pixel-tabs decision (Nano, 2026-12-07,
   card #1706).

**The real gap, which needs a seam change.** `ExternalTab::key` takes a closed `TabKey`
enum (Up, Down, Enter, ...). It carries no text, no modifiers, no mouse, no clipboard and no
IME. An editor cannot be built on it. The window already receives winit `Ime` events
(`window.rs`), so the data exists. The tab needs a second input path: `text(&str)`,
`ime(preedit | commit)`, `key_event(named key + modifiers)` and `mouse(pos, button, drag)`,
all default no-ops, plus `ime_cursor_rect()` so the OS candidate window sits at the caret. It also needs wheel deltas
and clipboard read/write: today `WindowEvent::MouseWheel` returns early when the tab owns the
body, and the clipboard is private to the window. S0 therefore includes `wheel(dx, dy)`,
`clipboard_get/set` and the window-side routing for each, not only new trait methods.
That is an `rusty_term::gui` change and belongs to `rusty-term-expert` before code.

## Build slices

Each slice is one PR, docs and code never together. All wait for Nano's approval of this
note.

| Slice | Content | Needs |
| --- | --- | --- |
| S0 | Tab input seam: text, IME, modifiers, mouse, wheel and clipboard, with window routing. | Expert review; independent |
| S1 | Buffer, edit log, undo, cursor and selection as pure code with tests (multibyte, CRLF, empty, boundaries). | Independent of Nexus |
| S2 | Read-only tab: document picker via `DocStore`, source view with wrap and scroll. | S0, a store wired in |
| S3 | Editing in the tab: typing, selection, IME, clipboard. In-memory until save. | S0, S1, S2 |
| S4 | Preview pane over `nexus-editor` `MarkdownParser`, independent scroll. | #1800 (partial unfreeze) |
| S5 | Save with compare-and-set and conflict UI. | #1798 gates and a shared writer (Q-ME5) |
| Later | WYSIWYG on `BlockTree` and `Transaction`; history view; reports read-only. | Separate card, own go-ahead |

S1 and S0 can start first and do not wait on Nexus.

## Overlap

- **#1589 virtualized_markdown.** Owns the store, the port and the mount. This note only
  consumes `DocStore`; it adds nothing to the crate.
- **#1800.** Unfreezes Nexus. This note names the minimal closure it needs (above).
- **#1798.** Owns the write gates. The tab defers to them.
- **Let Em Loose, Mill Board, Portfolio tabs.** No shared code except the tab trait.

## Risks

- IME and text input on Windows through winit is where pixel editors usually go wrong.
  S0/S3 are first for that reason, and S3 needs a real-window check, not only unit tests.
- `nexus-editor` carries a kernel closure for a parser the tab uses lightly. If the
  unfreeze proves heavy, Q-ME2's fallback is a thin comrak-based preview owned by Wheelhouse.

## Open questions

Recommendations in bold. To be logged in remind-me when Nano answers.

1. **Q-ME1. Engine seam.** Library calls to `nexus-editor`, or through the Nexus kernel IPC?
   **Library calls.**
2. **Q-ME2. Preview source.** Use `nexus-editor` `MarkdownParser` (needs #1800's partial
   unfreeze), or start with a comrak preview in Wheelhouse so S4 does not wait? **Use
   `nexus-editor`**, with the comrak preview as the fallback if the unfreeze slips.
3. **Q-ME3. First store.** Which `DocStore` adapter does the tab open: `rusty_vmd_files`,
   `rusty_vmd_sqlite`, or a config choice? **Config choice, files first**, as #1589 decided
   for the first adapter.
4. **Q-ME4. Editing before #1798.** Should the tab ship read-only until the write gates
   land? **Yes.**
5. **Q-ME5. Shared writer.** Who serialises writes so the tab and the mount cannot silently
   overwrite each other? **Save to the SQLite adapter, or route all writes through one
   owning process, before S5.** Owner-gated.
6. **Q-ME6. Preview scroll sync.** Defer it, or approve source positions in `nexus-editor`?
   **Defer.**
