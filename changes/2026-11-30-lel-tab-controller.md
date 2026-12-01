---
category: Added
changelog: LEL tab controller: inbox selection and the preview-then-confirm decision flow as a pure state machine (#1416 slice 6).
---
## 2026-11-30 - LEL tab controller

- **Added:** `gui/lel_tab.rs`, the Let Em Loose tab's state machine. Keys return the board call to make (`inbox_list`, `inbox_act`) and replies are fed back; a decision always goes as a dry run first and waits for an explicit confirm (the D58 confirm shows for an irreversible Approve); a stale `rev` re-reads the inbox and is never retried. No UI and no I/O.
- **Known limitations:** not wired to a window or to `rusty_mill_board --call` yet; the claims map and spend meter are not composed in (they need the task id).
