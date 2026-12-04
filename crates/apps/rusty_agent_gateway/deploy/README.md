# rusty_agent_gateway deploy: Claude CLI login refresher

The gateway reads the subscription login from the host CLI's `~/.claude/.credentials.json`
(`backendAuth.keyFile`, D341), but it never refreshes it (D340). This timer is meant to
make the host CLI refresh its own login shortly before it expires (#1412, Q85,
D~lel:1412:host-refresher, spec D~lel:1412:host-refresher-spec).

**Not yet verified live.** The script is tested only with a fake CLI and synthetic
credentials (`claude-login-refresh.test.sh`). Whether this `claude -p` call makes the real
CLI refresh before expiry is unproven until the journal on the host shows a `refreshed`
line logged before the old `expiresAt`. Until then it does not guarantee the gateway finds
a valid token.

| File | Installed to |
|---|---|
| `claude-login-refresh.sh` | `~/.local/bin/claude-login-refresh` |
| `claude-login-refresh.service` | `~/.config/systemd/user/` |
| `claude-login-refresh.timer` | `~/.config/systemd/user/` |
| `claude-login-refresh.test.sh` | not installed; `bash claude-login-refresh.test.sh` |

## What it does

Every 2 minutes the service reads only `claudeAiOauth.expiresAt`. With more than 10 minutes
left (`CLAUDE_LOGIN_REFRESH_MARGIN`, seconds) it exits at once. Otherwise it runs one minimal
call with the CLI's own login: `claude -p ok --model haiku --tools "" --strict-mcp-config
--disable-slash-commands --no-session-persistence`, output discarded, then checks that
`expiresAt` moved forward.

Journal lines (`journalctl --user -u claude-login-refresh`) hold times, seconds left, the
action and the CLI's exit code, never the token:

- `refreshed: ...`: the login now expires later.
- `not refreshed: ... attempt N of 5` (exit 1): offline, or the CLI did not refresh; the next tick retries.
- `exhausted: ...` (exit 1): 5 calls were made for this `expiresAt` without a refresh. No
  more calls are made until `expiresAt` changes (for example after `claude` is used by hand).
  The count lives in `~/.local/state/claude-login-refresh/attempts`, so it survives restarts.
  `CLAUDE_LOGIN_REFRESH_MAX_ATTEMPTS` changes the budget.
- `untrusted state: ...` (exit 1): the count file exists but can't be read or parsed, so the
  budget can't be checked and no call is made. Remove the file to reset it.
- `no login: ...` (exit 0): no credentials file or no `expiresAt`; nothing runs.

## Install (on the host, as the login's user; no root)

```sh
loginctl show-user "$USER" -p Linger   # must say Linger=yes, or the timer runs only while you are logged in
install -m 0755 claude-login-refresh.sh ~/.local/bin/claude-login-refresh
install -m 0644 claude-login-refresh.service claude-login-refresh.timer ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now claude-login-refresh.timer
```

Enabling lingering (`loginctl enable-linger`) is a system change: ask first.

## Remove

```sh
systemctl --user disable --now claude-login-refresh.timer
rm ~/.local/bin/claude-login-refresh ~/.config/systemd/user/claude-login-refresh.{service,timer}
rm -r ~/.local/state/claude-login-refresh
systemctl --user daemon-reload
```
