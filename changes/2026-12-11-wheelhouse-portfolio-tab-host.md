---
category: Added
changelog: Wheelhouse gains the Portfolio Intelligence tab (read-only): rows, pixel painting, `[portfolio]` config and the tab host. Not yet registered in the window.
---
## 2026-12-11 - Wheelhouse: Portfolio Intelligence tab host

- **Added:** `wheelhouse::portfolio::PortfolioHost` (card #1707, slice 3a), an `ExternalTab` that reads Portfolio Intelligence through `CliSource` on a worker thread when shown (and again when the read is older than 5 minutes), paints the view as pixels and scrolls with Up and Down. `[portfolio]` config keys: `cli`, `database`, `registry_id`, `policy`, optional `sync_config` and `derived` together, optional `stale_before`. A missing key shows a setup state naming it.
- **Known limitations:** not registered in the window: it waits for multi-tab hosting in `rusty_term::gui` (next PR). No refresh key (the tab seam has none), no per-project detail or dormancy chip (slice 4). Painting has no pixel snapshot test.
