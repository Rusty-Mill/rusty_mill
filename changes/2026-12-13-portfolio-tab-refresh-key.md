---
category: Added
changelog: The Portfolio Intelligence tab re-reads when R is pressed (card #1707).
---
## 2026-12-13 - Portfolio tab: refresh on R

- **Added:** the Portfolio tab handles the existing `TabKey::Refresh` (#2337) by re-reading Portfolio Intelligence's committed registry. One read at a time (a held R starts no second read), a closed or unconfigured tab ignores it, and Left, Right and Cycle still do nothing here. No other hosted tab changes.
- **Known limitations:** a refresh never runs a Portfolio Intelligence sync or derive (D1060), so it shows only what PI last published.
