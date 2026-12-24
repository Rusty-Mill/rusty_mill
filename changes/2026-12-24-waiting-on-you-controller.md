---
category: Added
changelog: Wheelhouse "Waiting on you" controller (pure): three board reads, one at a time, shown only when all came back whole (card #1871, slice 2a).
---
## 2026-12-24 - "Waiting on you" controller

- **Added:** `lel/waiting_tab.rs` in Wheelhouse. It asks for the inbox, the `needs-nano` cards and the `needs-hands-on` cards one at a time, drops a reply that is not for the read in flight, and shows the pane only when all three came back whole. A failed, paged or half-read refresh says why and keeps the last good pane; it never shows "Nothing waiting on you". A card read at two revisions refuses the refresh.
- **Known limitations:** read-only and not in the window yet (slice 2b: the board calls and the rows). Dismiss is slice 3.
