# Wheelhouse: Nexus frontend against the UI SDK (inventory, slice S)

Design only. No code, no card, no dependency. This is slice S of [UI-SDK.md](UI-SDK.md) (Q1032):
what the Nexus frontend needs, what `rusty_render` and U1 to U7 already give, and the gap slices
to propose. Nothing is carded until Nano approves. Facts were read from `Rusty-Mill/rusty_nexus`
at `b4a3d4a` and `rusty_mill` `main` on 2026-12-16. Nexus stays in its own repository; nothing
here moves into `rusty_mill`.

## Finding

The Nexus frontend is **not a screen set; it is a plugin workbench.** `shell/` is a Tauri 2 shell
with React 18, zustand and CodeMirror 6: about 121k lines of TypeScript and 6k of CSS, 148 `.tsx`
files, 147 test files. The shell starts empty and 65 plugins (61 first-party) contribute every
visible element through slots. So "rebuild it on the SDK" is four jobs of very different size:

1. **Widgets and screens** (lists, trees, forms, menus, dialogs): fits the SDK plan plus slice K.
2. **A text engine** (the editor is 22.6k lines and 172 CodeMirror extension files): the biggest gap, slice T.
3. **Drawing surfaces** (graph, canvas, minimap, icons, terminal, rendered markdown): the SDK draws boxes and text only; slices V, R, C.
4. **A workbench** (commands, keybindings, layout, popouts, settings, plugin host): not a widget concern; needs a decision (F below).

The data path is already host-neutral. Every plugin reaches the Rust core through one call,
`kernel_invoke` to `ipc_call(plugin, command, args)` (CLAUDE.md invariant 3), plus Tauri events. A Rust
frontend keeps that seam, in-process on native. That is the app's port, not the SDK's.

## What the frontend uses

| Area | Evidence in `rusty_nexus/shell` | Size or count |
| --- | --- | --- |
| Chrome and layout | `shell/` (App, Modal, ContextMenu, ResizeHandle, WindowControls), `workspace/` (leaf and pane tree, tabs, persistence, popouts), `plugins/nexus/{activityBar,rightPanel,statusBar,paneMode}` | Leaves, splits, tabs, tear-off windows, custom title bar, UI zoom |
| Workbench services | `registry/` (commands, keybindings with user overrides, slots, settings tabs, snippets, URI handlers), `host/` (`ExtensionHost`, `PluginAPI`, context keys, activation triggers) | 65 plugins in a default-on and default-off catalog |
| Editor | `plugins/nexus/editor` and `editor/cm/`: live preview, block handles, block-ref drag, link suggest, margin suggestions, ghost completion, LSP client, git gutter and blame, REPL gutters, breakpoints, database-view widgets inside the text, vim and emacs keymaps, multi-cursor, lint, search, diff view | 22.6k lines, 172 files |
| Visual panes | `canvas` (2D canvas, minimap, PNG export), `graph` (force layout, 2D canvas), `bases` (table, board, calendar, gallery, list, timeline), `activityTimeline`, `osArchitecture` | 6.3k, 2.1k, 7.4k lines. Only `bases`, `files` and `propertiesView` use virtual lists (`@tanstack/react-virtual`) |
| Terminal | xterm.js with WebGL, tabs, history, saved commands | 4.4k lines. The Rust side is `nexus-vt` and `rusty_term` already |
| Panels | files tree, git, search, AI chat and agent, sessions, memory, skills, MCP, workflow, debugger, processes, plugin management, theme picker, settings (3.6k), notifications, comments, outline, quick switcher, command palette | Mostly forms, lists, trees and tables over IPC |
| Rendered content | `marked` plus DOMPurify to HTML, Mermaid to SVG, `html-to-image` and `jspdf` for export | Inline images, tables, code, diagrams |
| Controls in use | 109 `<input>`, 31 `<select>`, 18 `<textarea>`, one `contentEditable`, 45 inline SVG, 34 clipboard calls, 32 drag and drop handlers, 21 `ResizeObserver`, 47 `requestAnimationFrame` | No `<iframe>` outside the community sandbox |
| Theming | 168 distinct CSS variables in use (Obsidian-style names: `--font-interface`, `--font-text`, `--font-monospace`); themes and snippets arrive over IPC; dark and light by category | Fonts are user-configurable, 350 `fontFamily` uses |
| Icons | `lucide-react` plus two in-repo icon modules | Stroke icons |
| Accessibility | `jsx-a11y` lint, a focus-trap hook, ARIA in 85 files | Roles and labels today |
| Host services | `@tauri-apps`: core IPC (14 files), window (6), fs (5), dialog (4), events (4), clipboard (2), shell, os, global shortcut | 28 files touch Tauri |
| Plugin tiers | Community plugins in a sandboxed iframe, declarative `PanelNode` (vstack, hstack, text, heading, button, spacer) | A node tree already, not HTML |

## Need to SDK map

Status: **have** (exists on `main`), **planned** (slice in UI-SDK.md), **gap** (new slice below), **app** (not an SDK concern).

| Need | Gets it from | Status |
| --- | --- | --- |
| Flex layout, hit-test, focus order | `tree.rs`, `Focus` | have |
| Glass, flags (motion, transparency, contrast), springs | L1 to L3, U1 | have, then U1 |
| Scroll and clip, content under a glass header | U2 | planned |
| Shared metrics and one `Look` | U3 | planned |
| Click, key and scroll routing to messages | U5 | planned |
| Button and list row | U6 | planned |
| Roles, labels, DOM mirror, `accesskit` | U7 with G6 | planned |
| Windowed lists and trees (file tree, search results, bases table, graph node lists) | U2 clips; every row still builds | gap, in K (build only visible rows) |
| Checkbox, tabs, tree, menu, popover, dialog, tooltip, splitter, select, form rows | `widgets.rs` has segmented, select, switch, slider, row, notice as pixmaps, not nodes | gap: K |
| Overlays and z-order (menus, dialogs, palette, toasts, modals that trap focus) | `Dir::Stack`, glass over glass capped at two layers | gap, in K (one overlay layer plus focus trap) |
| Editable text: caret, selection, IME, clipboard, undo, wrap | display only | gap: T |
| Editor decorations, inline widgets, gutters, block handles, multi-cursor | none | gap: T2 |
| Vim and emacs keymaps, LSP, ghost completion, git gutter | none | app, on top of T |
| Lines, curves, paths, strokes, transforms, hit-test on shapes (graph, canvas, minimap, stroke icons) | `Item` is Quad, Border, Glass, Text, Image | gap: V |
| Styled spans, wrapped paragraphs, tables, code, inline images (rendered markdown, chat, diffs) | single-style `TextRun`, no wrap | gap: R |
| Embed an externally painted region (terminal cells, a canvas) | none | gap: C |
| Terminal | `rusty_term`, `nexus-vt`, Wheelhouse already hosts cells | have, needs C |
| Themes: 168 variables, user fonts, snippets | `Chrome` has about 13 tokens; two embedded fonts (137 KB) | gap: token set and font loading, in P and T3 |
| Icons | built-in icon set; no vector paths | gap: V (stroke icons are paths); SVG not assumed |
| Window, clipboard, dialogs, file drop, global shortcut, zoom, tear-off windows, custom title bar | none; Wheelhouse hosts through `rusty_term::gui` (winit) | gap: H |
| Browser target | `rusty_board_web` (board only), CPU canvas rung | gap: X |
| Consume from another repo | ADR-0013 git tag pins; `rusty_render` pulls `rusty_term_core` for `Theme` | gap: P |
| Commands, keybindings with overrides, slots, settings registry, plugin host, workspace layout and persistence | not in the SDK, by design (no widget trait, no retained objects) | gap: B (D1160) |
| Data, IPC, stores | `kernel_invoke` / `ipc_call` | app |
| Mermaid, PDF and PNG export, Notion | libraries, not UI | app, later |
| Community iframe plugins | `PanelNode` maps onto `Node` directly | app, cheap once K exists |

## Gap slices (proposed, not carded)

One card and one PR each; docs and code never share one. Each names its two call sites.

| Slice | Content | Call sites | Depends on |
| --- | --- | --- | --- |
| P | Out-of-tree consumer built by tag in CI, with a gallery app; decouple `Theme` from `rusty_term_core` or accept it; a wider token set mapped from Nexus's 168 variables; stated API stability per tag | Wheelhouse, a standalone native consumer | none. Start first; it fails cheaply. Proves a pinned, locked consumer against fixtures; touches no Nexus transport, thaw or live IPC |
| C | Custom-paint node: the app paints a rect, the tree owns layout, hits and focus | terminal, editor viewport | U2 |
| H | Native host: window, wgpu surface, `Input` translation, on-demand frames, OS flags, clipboard, dialogs, file drop, several windows, custom title bar. Absorbs the input seam of the markdown note (its S0) | Wheelhouse, a Nexus skeleton | U1, U2, U5, P. Needs `rusty-term-expert` review, because it touches `rusty_term::gui` |
| T | **T1** buffer, selection, IME, clipboard, undo, wrap and caret as one editable node (the markdown note's S0 and S1, same code). **T2** decorations, inline widgets, gutters, block handles, multi-cursor. **T3** fonts, fallback, shaping and bidi, on measured need | markdown editor tab (#1799), Nexus editor, every `<input>` | T1: H. T2: V, R. T3: after R (shaping and fallback need R's span model first) |
| K | Widget kit as node builders: checkbox, tabs, tree, menu, popover, dialog and overlay layer with focus trap, tooltip, splitter, select, form rows, windowed lists | Mill Board confirmations, settings and file-tree screens | U2, U5, U6, T1 for text fields |
| V | Vector items: line, polyline, bezier path, stroke and fill, transform, clip, shape hit-test; the stroke icon set | graph and canvas panes, icons, minimap | U2. CPU and wgpu both |
| R | Rich text blocks: spans with weight, colour and links, wrapping, code, tables, inline images; a model that comes from `nexus-editor`'s `BlockTree`, not HTML | markdown preview (#1799), AI chat and diff views | V for rules and borders. R covers Latin spans, wrap, tables, code and images with the two embedded fonts; non-Latin shaping and fallback arrive later in T3 |
| X | Generic web host: canvas, input, DOM mirror, fetch shim. **Blocked on transport**: the Nexus core is in-process on native, and `nexus-remote` and `nexus-bootstrap` are frozen | `rusty_board_web`, a Nexus skeleton | H, U7, D1146 approval for glue crates. Last |

Slice **B, workbench** (D1160): commands, keybindings, layout, tabs and settings live in a
separate crate above the SDK, not in `rusty_render`. **Wheelhouse is the first user**; Nexus adopts
it later and is the second call site. B is extracted from Wheelhouse's existing tab and `ExternalTab`
seam after K, so its API comes from use. Nexus's plugin host and slots stay Nexus's until it adopts B.

## Order

```
P (standalone native consumer, fixtures; no Nexus transport)
U1, U2 --> C --> H --> T1 --> K --> B (workbench, Wheelhouse first)
U5, U6 ---------^                    |
                                     +--> Tier A parity: Wheelhouse, then Nexus as B's second caller
V --> R --> T2 --> T3                    (Tier B)
H, U7 --> X (last, blocked on transport)
```

1. **P first**, in parallel with U1 and U2. It proves a pinned, locked standalone native consumer against fixtures, with no Nexus transport, thaw or live IPC, and settles theme coupling before any API grows.
2. **C, H, T1, K** next. With U5 and U6 they make a **pre-B demo: non-parity.** It proves only these seams: out-of-tree consumption (P), embedded paint (C), host and input (H), editable text (T1) and the widget kit (K). It has no commands, keybindings, layout or settings, so it is not Tier A.
3. **B (workbench)** after K, built in Wheelhouse first (D1160). **Tier A parity** (file tree, tabs, command palette, status bar, plain editor, terminal, settings) needs K, then B in Wheelhouse, then Nexus adopting B as its second caller.
4. **Tier B**: V, then R (before T2, which depends on it), then T2, then T3. **X** last.

## What parity means (a scope question for Nano)

The 65 plugins sort by the SDK piece they need, which gives a cut line for "rebuild":

| Tier | Plugins | Needs |
| --- | --- | --- |
| A, workbench | files, editor (plain), terminal, commandPalette, quickSwitcher, activityBar, rightPanel, statusBar, search, settings | P, C, H, T1, K, B |
| B, rich editor and views | editor live preview, outline, noteContext, comments, canvas, graph, bases, activityTimeline | V, R, T2 (then T3) |
| C, panels | git, ai, agent, sessions, memory, skills, mcp, workflow, debugger, processes, notifications, pluginsMgmt, themePicker and the rest | K only, over existing IPC |
| D, not rebuilt first | community iframe sandbox, Mermaid, PDF export, Notion, collab | libraries or later |

Rebuilding Tier A is a few slices; Tier B is most of the work (the editor alone is 22.6k lines).
Whether "rebuild the Nexus frontend" means A, A to C, or all is Nano's call and sets the length of
the road.

## Risks

| Risk | Mitigation |
| --- | --- |
| The editor is under-estimated (T2 matches a mature CodeMirror stack) | T1 ships first and is shared with #1799; T2 only on a stated parity target |
| Workbench grows inside the SDK | D1160: separate crate B, Wheelhouse first, Nexus later |
| Web host blocked by the frozen transport | X last; ask separately about unfreezing `nexus-remote` |
| `rusty_render` grows heavy for wasm | Each slice reports its wasm delta (D1141); split to `rusty_ui` only if threatened |
| Nexus is "a source, not a target for new integrations" (FROZEN.md) | The rebuild reads Nexus and consumes its Rust crates by tag; it does not change the TypeScript shell |

## Asks

1. Approve this slice set (P, C, H, T, K, V, R, B, X) and the order, so each can be carded.
2. Choose the parity cut: Tier A, A to C, or all.
3. (Decided, D1160) workbench is crate B above the SDK; Wheelhouse first, Nexus later.
4. Confirm the first vertical (Tier A list above).
