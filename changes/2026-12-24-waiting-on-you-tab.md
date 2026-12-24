---
category: Added
changelog: Wheelhouse "waiting on you" strip tab: Decisions, Choose and Do as plain rows, read-only, R reads again (card #1871, slice 2b).
---
## 2026-12-24 - "Waiting on you" tab

- **Added:** a second hosted tab, "waiting on you", beside "let em loose" (`lel/waiting_ui.rs`, GUI D1260). It reads the inbox and the `needs-nano` and `needs-hands-on` cards through the board client, one read at a time, and paints the three groups with an empty note each. Loading says so; a failed read shows the reason with the last good pane under it, never the empty note. Up and Down move the selection, R reads again; no other key does anything.
- **Changed:** `lel/view.rs` shares its layout constants and heading painter with the new tab. `Board::run_waiting` runs the two read kinds; no write op is named.
- **Known limitations:** the pane shows only what the board credential may read (it says so under the list); no Dismiss yet (slice 3), no chip count on the strip, no visual frames; the step line is the card's `state` only.
