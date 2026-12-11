---
category: Changed
changelog: rusty_term comments name the hosted tab generically; no Wheelhouse, [lel] or lel.html names remain in them (#1705 slice 4, comments only).
---
## 2026-12-08 - rusty_term stops naming the LEL tab (#1705)

- **Changed:** doc comments in `rusty_term` gui, config and child_env say "hosted tab"; no code or behaviour change.
- **Known limitations:** `BOARD_TOKEN` scrubbing stays in `child_env` (token isolation is unchanged). The decision-log note for the move is not in this PR: it needs a global-log entry (AGENTS.md "Decisions and questions"), which this docs-only PR may not write.
