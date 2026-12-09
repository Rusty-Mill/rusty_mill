---
category: Fixed
changelog: Builder heredocs no longer leave files empty in lel-jail; zsh's TMPPREFIX points at the session TMPDIR.
---
## 2026-12-08 - LEL builders: zsh heredocs in the jail

- **Fixed:** `rusty_orch builder run` sets `TMPPREFIX` to `<session TMPDIR>/zsh` in `jail.json`. zsh ignores `TMPDIR` and writes each heredoc to `/tmp/zsh*`, which the jail doesn't have. The heredoc failed after `> file` had created the file, so the file was left empty. The Claude CLI's shell tool prefers zsh unless `SHELL` names bash. In run `toy-1412f` on 2026-12-07, this left a builder with empty test files that "passed". No new jail root.
- **Changed:** the free handshake (`1318-acp-handshake.py`) sets the same `TMPPREFIX`. Inside the jail, before the network check, it has each of `sh`, `bash` and `zsh` that exists write a heredoc to a file and read it back. If any fails, the free pass stops (exit 96).
- **Tests:** `jail_file`'s test checks `TMPPREFIX`. The heredoc check passes in a plain shell and stops on a shell whose heredoc leaves the file empty. zsh isn't on CI, so the in-jail zsh case is checked by the free pass on the host.
