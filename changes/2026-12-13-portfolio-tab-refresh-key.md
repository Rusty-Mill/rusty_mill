---
category: Added
changelog: The Portfolio Intelligence tab re-reads on a plain R key (card #1707).
---
## 2026-12-13 - Portfolio tab: refresh key

- **Added:** `TabKey::Refresh`, sent for a plain R press (once per press, no Ctrl, Alt or Cmd). The Portfolio tab re-reads Portfolio Intelligence's committed registry; one read at a time, and an unconfigured tab ignores it. The Let Em Loose tab ignores it.
- **Known limitations:** a refresh never runs a Portfolio Intelligence sync or derive (D1060), so it shows only what PI last published.
