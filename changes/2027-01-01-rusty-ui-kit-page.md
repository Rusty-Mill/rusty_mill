---
category: Added
changelog: rusty_ui kit page: every widget on one page, a window example and a pinned golden (card #1865).
---

## 2027-01-01 - rusty_ui kit page (card #1865)

Refs card #1865. One page (`rusty_ui/tests/support/kit_page.rs`) builds every
widget of the kit from `rusty_ui` alone: tabs, a form section with a select and
a checkbox, a tree and a windowed list in a splitter, a button, and two layers
(the select's options, and a confirm dialog with a tooltip and a menu). The
`kit_page` test composes it at 1x and 2x (every widget a target inside the
window, layers hold Tab) and pins the CPU-painted fingerprint, the golden
that native and wasm runs both check. The host example `kit`
(`cargo run -p rusty_render_host --features softbuffer --example kit`) shows
the same page in a window. Second call sites for the widgets; no library code
changes.
