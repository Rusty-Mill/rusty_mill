# Wheelhouse: a UI SDK over the render layer (design note)

Design only. No code, no new crate, no dependency. Choices approved in D1156; implementation
starts per card, each gated as stated below. Facts were read from `main` at
`22053d16` on 2026-12-16. Decisions are cited by number, not restated: D1125, D1131, D1132,
D1140, D1141, D1142, D1143, D1146 (render layer, glass, web budget, web glue crates) and D1156
(this note's choices, answering Q1028 to Q1031).

## Finding: most of the SDK already exists

The ask is a reusable widget layer with glass built in. `rusty_render` already holds most of its
parts, so this is mainly promotion and gap-filling, not a new toolkit.

| Part | Where it is today | Gap |
| --- | --- | --- |
| View tree and flex layout | `tree.rs`: `Node` (row, column, stack, gap, pad, grow, fill, border, inset, id, focusable), `compose` returns a `Frame` (scene, hits, focus order) | No glass node, no scroll or clip, no text wrap |
| Hit-test and focus | `Frame::hit_test`, `Focus` (one owner, next and prev) | Each tab maps keys and clicks to actions by hand |
| Scene and glass | `scene.rs`: `Item::Glass`, `Material` (tint, opacity, rim, blur, refraction); CPU fallback and wgpu pass merged (L1 #2427, L2 #2429) | Reachable only by writing `Item`s, not from a `Node` |
| Motion and accessibility flags | `motion.rs`: `Spring`, `Flags` (reduce motion, transparency, high contrast), `Material::resolved` (L3 #2433) | Nothing applies `Flags` to a frame; no caller yet |
| Theme | `Chrome::from_theme(&Theme)`: colour tokens, dark and light (rusty_term D5, D25) | No glass preset; metrics (margin, radius, strip height) are constants per painter |
| Widgets | `widgets.rs`: segmented, select, switch, slider, list row, notice, painted straight into a `Pixmap` for the settings page; `#![allow(dead_code)]` | Not tree nodes, so no hits, focus, glass or scene |
| Backends | CPU `Pixmap`; `rusty_render_wgpu` (native; web rungs are G5) | None for the SDK |
| Callers | Mill Board: `rusty_board_ui::paint::view()` returns a `Node`. Portfolio: `wheelhouse/src/portfolio/paint.rs` paints a `Pixmap` directly. LEL and the settings page: pixmap widgets in `rusty_term::gui` | Portfolio is the second real caller |

One correction to the brief: **PR 2433 (glass L3) has merged**, so L5 (#1845) no longer waits on it.

## Principles for what follows

- A widget is a **function** returning a `Node` from data (`fn button(label, id, look) -> Node`).
  No widget trait, no retained widget objects, no inheritance. The tab's model stays owned by its
  controller; `view(&Model) -> Node` stays pure and golden-testable without a GPU.
- Add nothing without two real call sites. Each addition below names its two.
- The SDK knows no backend, no OS and no network. Hosts read settings and the clock and pass them in.

## Acceptance target: rebuild the Nexus frontend on it

Nano's end goal (2026-12-16): take the SDK and rebuild the Nexus frontend, and apps like it.
Nexus now lives in its own repository (`Rusty-Mill/rusty_nexus`). Slice S is done: its frontend is
a plugin workbench of about 121k lines of TypeScript, mapped to this plan and to the gap slices in
[NEXUS-FRONTEND-INVENTORY.md](NEXUS-FRONTEND-INVENTORY.md). The table below was written before that
read; where they differ, the inventory wins (it adds slices C, V and R and a decision on workbench
scope).

The target adds a rule: **the SDK must build and run from outside `rusty_mill`**, with no
Wheelhouse code. The two callers the principles ask for become Wheelhouse and an out-of-tree app.

| Need | Today | Gap and proposed slice |
| --- | --- | --- |
| Consume from another repo | ADR-0013: git dependency pinned to a `libs-*` tag; no crates.io. Works for `rusty_render` and `rusty_render_wgpu` | **P**: a tiny out-of-tree consumer built by tag in CI proves it. `rusty_render` pulls `rusty_term_core` (feature `gui`) only for `Theme`, so an outside app inherits the terminal core; decouple the theme or accept the cost (the pilot note already marks it "to be reconsidered"). Stated API stability per tag |
| A window and event loop | Hosts are Wheelhouse (winit through `rusty_term::gui`) and `rusty_board_web`; the SDK has none | **H**: a reusable native host: window, wgpu surface, `Input` translation, clock, `Flags` from the OS, on-demand frames. Wheelhouse adopts it |
| Browser target | `rusty_board_web` is board-specific; wasm glue crates approved for its WebGPU rung only (D1146) | **X**: a generic web host (canvas, input, fetch shim, DOM mirror). Needs its own approval for the glue crates beyond D1146 |
| Text input | Display only; Latin; no caret, selection, IME or clipboard | **T**: editable text field and multi-line editor, shared with the Markdown editor tab (#1799). The largest unknown; shaping and bidi stay a dependency question on measured need |
| Widget coverage | Plan has button and list row (U6) | **K**: checkbox, tabs, tree, menu and popover, dialog, tooltip, splitter, text field. Pick from Nexus's real screens (S), not from a catalogue |
| Large lists and trees | U2 clips and scrolls; every row still builds | Windowed rows (build only visible) in U2 or K |
| Fonts, icons, images | Two embedded fonts (137 KB), built-in icon set, `Item::Image` | Custom fonts and an icon source decided in S; SVG is not assumed |
| Accessibility | Flags, then roles and labels (U7) | Same for any app; U7 is already planned |
| Docs and examples | This note only | A short gallery app as part of P, so a new app copies a working one |

Not an SDK concern: data, networking and app state. The app owns them; views are pure functions of its model.

## Crate boundaries

```
rusty_font, rusty_term_core (theme)
        |
   rusty_render  <- the SDK: tree, focus, motion, chrome, widgets, scene, CPU backend
     |      |
rusty_render_wgpu   rusty_board_ui (Mill Board view model + view())
     |                     |
  hosts: wheelhouse (native), rusty_board_web (browser)      wheelhouse/portfolio (stays put)
```

- **No new crate now** (D1156). Everything lives in `rusty_render`, which already
  builds for `wasm32` and runs its goldens there in CI (PR 2432). A `rusty_ui` split is justified
  only if the widget code outgrows the primitives or a consumer wants nodes without the CPU backend.
- Painters stay with their data: board in `rusty_board_ui`, Portfolio in `wheelhouse/src/portfolio`.
  A `rusty_portfolio_ui` crate waits for a second caller (the browser), which does not exist.
- `rusty_render_wgpu` is the only crate that draws glass with blur. The SDK stays free of `wgpu`,
  `wasm-bindgen`, `web-sys` and `js-sys` (D1146 limits those to the WebGPU rung of `rusty_board_web`).

## Minimal API

Existing names are kept. Everything marked **new** is additive unless stated.

**Glass as a node (new, slice U1).**
`Node::glass(material: Material, radius: f32) -> Node`, used where `fill` is used today. `compose`
emits `Item::Glass` for it in paint order, so glass over glass keeps the two-layer cap of the
glass note. Hit-test and focus treat it as any box. No existing signature changes.

**Flags reach glass at one point (new, slice U1).**
`Frame::with_flags(self, flags: Flags) -> Frame` maps every `Item::Glass` through
`Material::resolved`. Views never see flags and backends never read them, so reduced
transparency and high contrast hold on every backend, including the CPU and canvas fallbacks,
without a second code path. Reduced motion needs no frame step: it is already inside
`Spring::step(dt, target, flags)`.

**Look (new, slice U3; changes signatures, needs its own ask).**
Painters pass `(&Chrome, f32)` everywhere. Board and Portfolio each define `STRIP_H`, `INSET`
and a margin. A small `Look { chrome, scale, flags }` plus shared metrics replaces the tuple and
the duplicates, and carries the glass preset: `Chrome::glass(&self) -> Material`, derived from the
existing tokens (no new colours, per the glass note; named presets wait for rusty_term Q75).

**Scroll and clip (new, slice U2).**
`Node::scroll(offset)` clips its children and shifts them. Board and Portfolio both compute
`skip` and `visible` rows by hand today; this replaces that arithmetic and, together with
`Dir::Stack`, lets content pass **under** a glass header. Text wrap is added only if the second
caller needs it (Portfolio evidence text is the candidate); the Markdown editor (#1799) is the
third caller and decides caret, selection and IME, which this note does not design.

**Input routing (new, slice U5, after two callers are on the tree).**
`Frame::route(&self, focus: &mut Focus, input: Input) -> Option<Msg>` where `Input` is click,
key or scroll and `Msg` is `(Id, Activate | Scroll)`. The controller's `update(&mut Model, Msg)`
stays pure. Hosts translate winit, DOM or `TabKey` events into `Input`; the SDK never sees them.

**Widgets as node builders (new, by demand, slice U6).**
Start with the ones a tab needs next: button and list row for the board's write confirmations
(`WRITE-ACTIONS.md`), then switch and segmented if a tab needs them. The pixmap versions stay
for the settings page (D1156).

**Accessibility (slice U7, with G6 #1835).**
`Node` gains an optional role and label; `Frame` exposes them as a list of (rect, role, label).
That one list feeds the DOM mirror in the browser and `accesskit` natively, so the three flags
and the semantics come from the same tree.

## How glass and the flags flow

```
host: OS settings + override -> Flags         host: clock -> dt
          |                                         |
model --view--> Node (glass nodes) --compose--> Frame --with_flags--> scene --> backend
                  ^                                                      CPU / canvas: tint + rim
                  | Spring values (held by the controller, stepped with dt)   wgpu: backdrop blur + refraction
```

- Springs live in the controller's state, are stepped by the host's `dt`, and are read by `view`
  (for example a glass `blur` or an overlay's offset). The host schedules the next frame only
  while a spring is not `at_rest`, so an idle window costs nothing.
- Glass shows only if something is behind it. The board strip sits above the cards today, so
  turning it to glass changes nothing visible. L5 must put the header in a `Dir::Stack` over the
  scrolling cards (needs U2), or use glass for overlays such as the approve and move confirmations.
- Contrast guard: text on glass keeps 4.5:1 and controls 3:1 against the worst backdrop (glass
  note, rusty_term D17, D27). The SDK's `with_flags` is the single place high contrast turns glass opaque.
- Terminal cells never become glass (glass note).

## Theming

Dark and light come from `Chrome::from_theme`; the glass preset and metrics are derived from
those tokens, so a theme change recolours glass with no new colour tables. Per-panel opacity
(D1142, L6 #1846) is one more input to the material the painter builds, clamped to the tested
floor; it needs Nano's answer before it is carded and is not part of the SDK's first slices.

## What migrates

| Surface | Moves to | Notes |
| --- | --- | --- |
| Mill Board tab | Already a tree. Gains glass header and overlays (L5), scroll (U2), `Look` (U3) | First proof of glass and of every new piece |
| Portfolio tab | `paint.rs` becomes `view() -> Node`, same seam as the board (U4); gets the glass preset | Second caller; keeps its host and `painted` cache. Read-only, no new keys |
| Browser board (`rusty_board_web`) | Same `view()`; CPU canvas rung exists (#2428). WebGPU rung (G5 PR B, D1146) draws glass with the L2 pass; WebGL2 (lazy, D1140) and canvas draw the translucent fill | Size is already over D1141 (172 KB gz); every slice reports its wasm delta |
| Markdown editor tab (#1799) | Built on the tree when its slices start | Third caller; decides wrap and text input |
| Settings page, LEL tab, terminal cells | **Stay as they are** (D1156) | Owned by `rusty-term-expert`; no new call site |

## Slice plan

One card and one PR each; docs and code never share one. The Card column points to the card;
its column, claim and any PR are on the board and in GitHub, not here.

| Slice | Content | Depends on | Card |
| --- | --- | --- | --- |
| U1 | `Node::glass`, `Frame::with_flags`, goldens on native and wasm | L1 #1841, L3 #1843 (merged) | #1851. Additive API approved (D1156). Unblocks L5 |
| L5 | Glass on the Mill Board chrome, flags filled by the host | U1; also U2 if the header floats over cards | #1845. After U1 (and U2 if floating) |
| U2 | Scroll and clip node; board drops its `skip` arithmetic | none | #1852 |
| U3 | `Look` and shared metrics; glass preset on `Chrome` | U1, U2 | #1853. Changes `rusty_board_ui` signatures: own ask before code |
| U4 | Portfolio tab onto the tree | L5, U1 to U3 (D1156 order) | #1854. Under #1707 |
| U5 | Input routing helper | U4 (two callers on the tree) | #1855. New public API: own ask before code |
| U6 | Button and list-row nodes | first need: write confirmations | By demand |
| U7 | Roles and labels on `Node`; DOM mirror and `accesskit` | G6 #1835 | With #1835 |
| W | Glass on the WebGPU rung; check against D1141 | G5 PR B (#1834), L2 | Needs a card, on Nano's go |
| S | Inventory of the Nexus frontend against the SDK | none | Done: [NEXUS-FRONTEND-INVENTORY.md](NEXUS-FRONTEND-INVENTORY.md), PR 2439 |
| P, C, H, T, K, V, R, B, X | Acceptance-target and gap slices | Order and dependencies in the inventory (D1159, D1160) | **Not carded.** Wait for Nano's approval of the set |
| L4, L6 | Frame budget and damage tracking; opt-in opacity | L4: any; L6: Nano's answer | #1844, #1846 |

`Frame` is `PartialEq`, so a scene diff gives L4 its damage region.

## Risks

| Risk | Mitigation |
| --- | --- |
| A "kit" grows beyond need | Two-call-site rule per slice; widgets by demand; no widget trait |
| `rusty_render` grows heavy for wasm | Each slice reports wasm size; the L1 wasm golden already runs in CI; split to `rusty_ui` if D1141 is threatened |
| Glass invisible because nothing is behind it | L5 states the layering (stack over scroll) and its golden shows the backdrop |
| Public API set too early | Only U1 is asked now; U3 and U5 change or add signatures and are asked later with evidence |
| Backends drift | One scene, `with_flags` applied once, shared goldens (glass note) |

## Choices and cards

The choices are D1156 (answers Q1028 to Q1031); read them there. U3 and U5 change or add public
API and still need their own ask before code.

Cards: U1 #1851, U2 #1852, U3 #1853, U4 #1854, U5 #1855; existing L4 #1844, L5 #1845, L6 #1846.
U6, U7, W and the Nexus acceptance slices have no card yet.
