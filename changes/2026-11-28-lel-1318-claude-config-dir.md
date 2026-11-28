---
category: Fixed
changelog: rusty_orch builders give the jailed Claude CLI its own writable config dir (CLAUDE_CONFIG_DIR) with the login linked read-only (D251).
---
## 2026-11-28 - Builders: a per-session Claude config dir (#1318, D251)

- **Fixed:** the #1318 free handshake showed the Claude agent SDK always writes a debug log under its config dir and dies under the read-only `~/.claude` root (D166). `rusty_orch builder run` now makes `<run>/claude` (0700) holding one symlink to `~/.claude/.credentials.json`, adds it as a write root and sets `CLAUDE_CONFIG_DIR` in the jail. `~/.claude` stays read-only and nothing is copied. `1318-acp-handshake.py` does the same.
- **Known limitations:** builders no longer load Nano's own Claude settings, CLAUDE.md or MCP servers. An OAuth refresh during a run lands only in the session dir; whether that affects the host login is unverified.
