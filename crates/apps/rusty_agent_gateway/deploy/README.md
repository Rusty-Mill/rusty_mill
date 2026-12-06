# rusty_agent_gateway deploy: host login refresher and loopback gateway service

The gateway reads the subscription login from the host CLI's `~/.claude/.credentials.json`
(`backendAuth.keyFile`, D341), but it never refreshes it (D340). This timer is meant to
make the host CLI refresh its own login shortly before it expires (#1412, Q85,
D355, spec D356).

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

# Gateway service: builders use the host login through 127.0.0.1

`rusty-agent-gateway.service` runs the gateway as a `systemd --user` service on
`127.0.0.1:18412` with `claude-gateway.yaml`: one route, `POST /v1/messages`, forwarded to
`https://api.anthropic.com` with the host CLI's login from `backendAuth.keyFile`, re-read when
the refresher's CLI rewrites it (#1412, D335, D341, D~lel:1412:gateway-service). It listens on
loopback only: `--host 127.0.0.1` matters, because the binary's default is `0.0.0.0`. The route
checks no caller credential, so any local process on the host can use the login through it.

| File | Installed to |
|---|---|
| `rusty-agent-gateway.service` | `~/.config/systemd/user/` |
| `claude-gateway.yaml` | `~/.config/rusty-agent-gateway/claude.yaml`, with `@HOME@` replaced by `$HOME` |
| `agentgateway` (built from a recorded `main` sha) | `~/.local/bin/agentgateway` |

## Install (on the host, as the login's user; no root)

The refresher above must be installed and `Linger=yes` (see its install).

```sh
git rev-parse HEAD                                   # record the main sha you build
cargo build --release -p agentgateway
install -m 0755 target/release/agentgateway ~/.local/bin/agentgateway
cd crates/apps/rusty_agent_gateway/deploy
mkdir -p ~/.config/rusty-agent-gateway
sed "s|@HOME@|$HOME|" claude-gateway.yaml >~/.config/rusty-agent-gateway/claude.yaml
~/.local/bin/agentgateway --check --file ~/.config/rusty-agent-gateway/claude.yaml
install -m 0644 rusty-agent-gateway.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now rusty-agent-gateway.service
```

## Check

```sh
systemctl --user is-active rusty-agent-gateway
ss -ltn 'sport = :18412'                             # must show 127.0.0.1:18412 only
journalctl --user -u rusty-agent-gateway --no-pager -n 20
```

A client uses it with `ANTHROPIC_BASE_URL=http://127.0.0.1:18412` and a placeholder
`ANTHROPIC_AUTH_TOKEN`, which the gateway replaces. The journal never holds the key.

## Remove

```sh
systemctl --user disable --now rusty-agent-gateway.service
rm ~/.config/systemd/user/rusty-agent-gateway.service ~/.local/bin/agentgateway
rm -r ~/.config/rusty-agent-gateway
systemctl --user daemon-reload
```
