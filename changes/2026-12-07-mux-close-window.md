---
category: Added
changelog: The mux protocol has a `close-window` request, so a client can remove a window and its blocks.
---
## 2026-12-07 - close-window (C65 follow-up, D595)

- **Added:** `CloseWindow` (type 0x3a, `Features::CLOSE_WINDOW` = bit 66, method `close-window`). It closes a window and its blocks. It is refused, closing nothing, unless the caller may manage the window and close every block in it.
- **Wire change:** Proposed until Nano's wire review (D27). Bit 66 and type 0x3a were allocated from main on 2026-12-07; renumber if another PR took them.
- **Known limitations:** `rusty-mux-ctl layout apply` does not use it yet (a failed apply still leaves an empty window); that follows once this and the layout PR are both on main.
