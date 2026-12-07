---
category: Added
changelog: Wheelhouse gains the Portfolio Intelligence tab's read-only view model and source port (no I/O yet).
---
## 2026-12-07 - Wheelhouse: Portfolio Intelligence tab view model

- **Added:** `wheelhouse::portfolio` (card #1707, slice 1): the `PortfolioSource` port and a pure `View` (unconfigured, loading, empty, failed with the last good snapshot, ready with partial and truncated flags). Findings without evidence or Portfolio Intelligence's hedge are hidden and counted; wording keeps "candidate" and never says abandoned.
- **Known limitations:** no `portfolio-cli` adapter, drawing or tab registration yet (slices 2 to 4); the grant size is not reported by the CLI queries, so it is always absent.
