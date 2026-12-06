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
the refresher's CLI rewrites it (#1412, D335, D341, D362). It listens on
loopback only: `--host 127.0.0.1` matters, because the binary's default is `0.0.0.0`.

**Callers.** The route's `jwtAuth` lets through only a builder token orch minted
(726-sandbox-design §2: ES256, `iss` `lel-orch@<host>`, `aud` `lel-gateway`, short `exp`),
checked against orch's public key in `~/.config/rusty-agent-gateway/lel-orch.jwks.json`. Any
other request gets 401 before the login is used, and the caller's token never reaches Anthropic.
A token orch has withdrawn is refused from then on (orch's `<state>/tokens/revoked.jsonl`, read
again within a second of a change; D249, D250), and so is a token without a `jti`. A missing or
bad JWKS or revoked list stops the gateway starting. Limit: under `same_user` (D161) any unjailed
process running as the login's user can read the signing key, and the credentials file itself;
the check separates token holders from jailed processes without a token and from other users.

| File | Installed to |
|---|---|
| `rusty-agent-gateway.service` | `~/.config/systemd/user/` |
| `claude-gateway.yaml` | `~/.config/rusty-agent-gateway/claude.yaml`, with `@HOME@` and `@ISSUER@` filled in |
| `lel-orch-signing-key.sh` | not installed; run once per key: orch's key in `~/.config/lel-orch/keys/`, its JWKS beside the config |
| `lel-orch-signing-key.test.sh` | not installed; `bash lel-orch-signing-key.test.sh` |
| `agentgateway` (built from a recorded `main` sha) | `~/.local/bin/agentgateway` |

## Install (on the host, as the login's user; no root)

The refresher above must be installed and `Linger=yes` (see its install).

```sh
git rev-parse HEAD                                   # record the main sha you build
cargo build --release -p agentgateway
install -m 0755 target/release/agentgateway ~/.local/bin/agentgateway
cd crates/apps/rusty_agent_gateway/deploy
bash lel-orch-signing-key.sh "orch-$(date +%Y%m%d)"    # waits for Nano's yes (726 §11 signing key)
mkdir -p ~/.config/rusty-agent-gateway
ORCH_STATE=/path/to/orch/state                       # orch's --state; its tokens/revoked.jsonl must exist
sed -e "s|@HOME@|$HOME|g" -e "s|@ISSUER@|lel-orch@$(uname -n)|" \
    -e "s|@REVOKED@|$ORCH_STATE/tokens/revoked.jsonl|" claude-gateway.yaml \
    >~/.config/rusty-agent-gateway/claude.yaml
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

A builder uses it with `ANTHROPIC_BASE_URL=http://127.0.0.1:18412` and its orch token as
`ANTHROPIC_AUTH_TOKEN`, which the gateway checks and then replaces with the login. A request
without one gets 401. The journal never holds the key or the token.

Rotating the signing key: run `lel-orch-signing-key.sh` with a new kid (the old entry stays),
point orch at the new key, restart the gateway, and remove the old entry once its tokens expire.

## Remove

```sh
systemctl --user disable --now rusty-agent-gateway.service
rm ~/.config/systemd/user/rusty-agent-gateway.service ~/.local/bin/agentgateway
rm -r ~/.config/rusty-agent-gateway ~/.config/lel-orch/keys
systemctl --user daemon-reload
```
