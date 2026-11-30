---
category: Added
changelog: rusty_mill_board --call OP sends one /api request to a running board and prints the reply, for the LEL tab (#1416).
---
## 2026-11-30 - Board `--call` client verb

- **Added:** `rusty_mill_board --call OP --board-url URL [--call-args JSON]` posts to `/api/OP` with the token in `MILL_BOARD_CLIENT_TOKEN` and prints the JSON reply (non-2xx fails with status and body). The LEL tab spawns it for `inbox_list`, `lel_claims`, `lel_spend` and `inbox_act`, so the GUI holds no token or HTTP client (Nano, 2026-11-30).
- **Known limitations:** the tab itself does not call it yet.
