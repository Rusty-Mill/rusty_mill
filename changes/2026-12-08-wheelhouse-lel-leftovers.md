---
category: Changed
changelog: rusty_term comments name the hosted tab generically; decision logs note the Let Em Loose tab lives in Wheelhouse (#1705 slice 4, no code change).
---
## 2026-12-08 - rusty_term stops naming the LEL tab (#1705)

- **Changed:** doc comments in `rusty_term` gui, config and child_env say "hosted tab"; no code or behaviour change.
- **Known limitations:** `BOARD_TOKEN` scrubbing stays in `child_env` (token isolation is unchanged by decision).
