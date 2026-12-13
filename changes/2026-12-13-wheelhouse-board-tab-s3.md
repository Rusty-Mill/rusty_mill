---
category: Added
changelog: The Wheelhouse Mill Board tab lists the cards waiting on Nano and shows open milestone progress.
---
## 2026-12-13 - Wheelhouse Mill Board tab, slice S3

- **Added:** A "Needs Nano" panel (cards tagged `needs-nano` or `gate:owner`, deduped, done cards dropped, three rows plus "+N more") and a "Progress" strip with one bar per open milestone (done/total, blocked count). Read-only, through the board client.
- **Known limitations:** No card detail or 20 s poll yet (S4, S5). A failed read keeps the whole previous snapshot. Not run in a real window.
