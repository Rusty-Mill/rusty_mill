---
category: Security
changelog: lel-jail binds five standard device nodes and orch gives each builder session a private TMPDIR (D351 items 1 and 2).
---
## 2026-12-07 - lel-jail: device nodes and a builder TMPDIR

- **Security:** `lel-jail`'s root always binds `/dev/null`, `/dev/zero`, `/dev/full` (Landlock read and write) and `/dev/random`, `/dev/urandom` (read only). No other device exists inside. A missing node, or one that is not a character device, fails the launch closed (exit 125). This widens what the jail can open, so it needs independent review (D351).
- **Changed:** `rusty_orch builder run` adds a private per-session `<run>/tmp` write root and sets `TMPDIR` to it; it is removed with the session. `ClaudeConfig` is renamed `SessionDir`; new `session_tmp`.
- **Not in this change:** D351 item 3, the free pass's login-shell check, which goes in the toy-run scripts (#2155).
- **Tests:** a shell inside the jail writes to `/dev/null`, reads `/dev/zero` and `/dev/urandom`, is refused a write to `/dev/urandom`, and finds no `/dev/tty` or `/dev/shm`; it fails without the change. A missing node, a regular file and a symlink are refused as devices. The session temp dir is new, private and removed on drop.
