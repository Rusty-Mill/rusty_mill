---
category: Added
changelog: rusty_term's GUI can host several app tabs in the strip through run_attached_tabs; run_attached is unchanged for existing callers.
---
## 2026-12-11 - rusty_term: host several app tabs

- **Added:** `rusty_term::gui::run_attached_tabs` takes a factory that returns any number of `ExternalTab`s, drawn in order in the strip. `run_attached` keeps its signature and delegates with at most one tab, so no existing caller changes. Each tab's `Poster` carries its place, so a worker's reply reaches the tab that asked; opening a tab closes the others, and keys, confirms and repaints follow the open tab.
- **Known limitations:** the strip's inbox chip belongs to the first tab only (a chip per tab comes with the Portfolio dormancy chip). Nothing registers a second tab yet.
