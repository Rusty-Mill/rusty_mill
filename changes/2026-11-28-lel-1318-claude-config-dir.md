---
category: Fixed
changelog: rusty_orch builders give the jailed Claude CLI its own writable config dir (CLAUDE_CONFIG_DIR) with the login linked read-only (D251).
---
## 2026-11-28 - Builders: a per-session Claude config dir (#1318, D251)

- **Fixed:** the #1318 free handshake showed the Claude agent SDK always writes a debug log under its config dir and dies under the read-only `~/.claude` root (D166). `rusty_orch builder run` now makes `<run>/claude` (0700) holding one symlink to `~/.claude/.credentials.json`, adds it as a write root and sets `CLAUDE_CONFIG_DIR` in the jail. `~/.claude` stays read-only and nothing is copied. `1318-acp-handshake.py` does the same.
- **Fixed:** the config dir is disposed of on every end. orch holds it as a guard that removes it with whatever the CLI wrote there once the session ends, stored, failed or aborted, so no login or session state stays in the retained run dir; `acp.log` stays. The removal unlinks the login symlink and never follows it. The handshake helper removes its copy too, and the toy run's read-back never copies one.
- **Known limitations:** an orch killed without unwinding (SIGKILL, power loss) leaves its session's dir until removed by hand; a later session never reuses it. builders no longer load Nano's own Claude settings, CLAUDE.md or MCP servers. An OAuth refresh during a run lands only in the session dir; whether that affects the host login is unverified.
