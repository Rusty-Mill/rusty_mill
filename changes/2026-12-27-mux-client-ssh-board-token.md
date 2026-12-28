---
category: Security
changelog: The ssh processes rusty_mux's client starts, inside Wheelhouse too, no longer inherit the Mill Board token.
---
## 2026-12-27 - The mux client's ssh helpers no longer get the board token

- **Security:** `rusty_mux_client`, which Wheelhouse links, started `ssh` (the hostname lookup, the forward, the Windows bridge) and the forward's watchdog shell with its own environment, so they and anything `ssh` ran received `MILL_BOARD_CLIENT_TOKEN`. Every process the crate starts now has the variable removed, and a test fails when a new one keeps it.
