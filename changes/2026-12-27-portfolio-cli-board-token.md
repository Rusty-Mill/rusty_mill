---
category: Security
changelog: In Wheelhouse, the Portfolio CLI no longer inherits the Mill Board token.
---
## 2026-12-27 - The Portfolio CLI no longer gets the board token

- **Security:** Wheelhouse started the configured Portfolio CLI with its own environment, so the CLI and anything it started received `MILL_BOARD_CLIENT_TOKEN`. The variable is now removed, and a test fails when a new process started by the wheelhouse crate keeps it without being listed as meant to.
- **Known limitations:** the `ssh` helpers started by `rusty_mux_client` still inherit it; this change does not cover them.
