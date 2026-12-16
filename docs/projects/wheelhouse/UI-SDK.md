# Wheelhouse: a UI SDK over the render layer (design note)

Design only. No code, no new crate, no dependency. This note is a **proposal**; it authorizes
no implementation, and no slice is carded until Nano approves. Facts were read from `main` at
`22053d16` on 2026-12-16. Decisions are cited, not restated: D1125 (render layer, wgpu target),
D1131 and D1132 (glass is a core look; chrome only), D1140 and D1141 (WebGL2 lazy; about 150 KB
gz first load), D1142 (opt-in panel opacity, proposal), D1143 (wgpu 31), D1146 (web glue crates,
WebGPU rung only). Open choices are Q1028 to Q1031.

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

- **No new crate now** (Q1028; recommended). Everything lives in `rusty_render`, which already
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
for the settings page (Q1031).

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
| Settings page, LEL tab, terminal cells | **Stay as they are** (Q1031) | Owned by `rusty-term-expert`; no new call site |

## Slice plan (not carded)

One card and one PR each; docs and code never share one. Existing cards are named, not changed.

| Slice | Content | Depends on | Notes |
| --- | --- | --- | --- |
| U1 | `Node::glass`, `Frame::with_flags`, goldens on native and wasm | L1 #1841, L3 #1843 (both merged) | Additive public API; Q1029. Unblocks L5 |
| L5 (#1845, exists) | Glass on the Mill Board chrome, flags filled by the host | U1; U2 if the header floats over cards | Waits on nothing else now |
| U2 | Scroll and clip node; board drops its `skip` arithmetic | none | Needed by L5's header; Portfolio is the second caller |
| U3 | `Look` and shared metrics; glass preset on `Chrome` | U1, U2 | Changes `rusty_board_ui` signatures: ask first |
| U4 | Portfolio tab onto the tree | U1 to U3, Q1030 | Under #1707; own card |
| U5 | Input routing helper | U4 (two callers on the tree) | Replaces hand-written key maps |
| U6 | Button and list-row nodes | first need: write confirmations | By demand only |
| U7 | Roles and labels on `Node`; DOM mirror and `accesskit` | G6 #1835 | One tree feeds both |
| W | Glass on the WebGPU rung; check against D1141 | G5 PR B (#1834), L2 | WebGL2 and canvas keep the tint fill |
| L4 (#1844), L6 (#1846, exist) | Frame budget and damage tracking; opt-in opacity | L4: any; L6: Nano's answer | `Frame` is `PartialEq`, so a scene diff gives L4 its damage region |

## Risks

| Risk | Mitigation |
| --- | --- |
| A "kit" grows beyond need | Two-call-site rule per slice; widgets by demand; no widget trait |
| `rusty_render` grows heavy for wasm | Each slice reports wasm size; the L1 wasm golden already runs in CI; split to `rusty_ui` if D1141 is threatened |
| Glass invisible because nothing is behind it | L5 states the layering (stack over scroll) and its golden shows the backdrop |
| Public API set too early | Only U1 is asked now; U3 and U5 change or add signatures and are asked later with evidence |
| Backends drift | One scene, `with_flags` applied once, shared goldens (glass note) |

## Open choices for Nano

Logged in remind-me; cite them, do not restate. None blocks the first slice except C2.

1. **Q1028, home:** grow `rusty_render` in place (recommended) or a new `rusty_ui` crate.
2. **Q1029, first public API:** approve U1 (`Node::glass`, `Frame::with_flags`) now so L5 can start (recommended).
3. **Q1030, order:** Portfolio moves onto the tree after L5 proves glass on the board (recommended), or first.
4. **Q1031, scope:** settings page and LEL tab keep their pixmap widgets (recommended), or are in scope.
