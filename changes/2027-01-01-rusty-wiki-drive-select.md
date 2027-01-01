---
category: Changed
changelog: rusty_wiki mount window: the drive is a select with a scrolling D: to Z: menu, not a cycling button (card #1865).
---

## 2027-01-01 - rusty_wiki drive select (card #1865)

Refs card #1865. First real-app consumer of the `rusty_ui` kit. The mount
window's Drive control was a button that stepped D, E, ... Z, D; it is now
`select` + `select_menu` in a `layer_scroll` (the 23 options are taller than
the 520 px window). An open menu is composed alone so Tab and clicks reach only
it; a click outside or Escape closes it without a change, an option sets the
drive and saves `ui.json`. `Settings::next_drive` becomes `set_drive`, which
accepts only `D`..=`Z` (`LETTERS`).

Checked by composed-frame tests at 1x and 2x (no display here, so the window
itself was not run). Other rows are unchanged.
