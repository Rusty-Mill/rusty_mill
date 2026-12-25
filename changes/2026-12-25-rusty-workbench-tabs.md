---
category: Added
changelog: rusty_workbench Tabs model: strip state, one open page, badges (card #1868).
---

## 2026-12-25 - rusty_workbench Tabs (card #1868)

Refs card #1868. A pure `Tabs` model drawn from Wheelhouse's tab seam: tabs in
order, at most one open page, per-tab badges set whether or not the tab is
open, `open`, `close`, `open_next` and `open_prev` returning what changed.
No rusty_term change; adopting it in the window is a later slice (D1266).
