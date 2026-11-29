# #1645 Paste-ready prompt for Nano: publish the Let Em Loose inbox to claude.ai

Status: 2026-11-29, ready to run once this PR is merged. Authority: D252 (route: the BaileyAi inbox board becomes a second claude.ai connector), D268 (your go-ahead for Tailscale Funnel on BaileyAi plus the `claims` guard). `verify` and the #1551 anchor timer are **not** installed: they still need your own authorisation (D213, D224). No model is called ($0).

The work is a committed script, `1645-expose-inbox.sh`. Nothing gets pasted into a terminal.

## Before you start (Nano)
- **Tailscale on BaileyAi**, logged in, with MagicDNS and HTTPS certificates enabled for the tailnet and the `funnel` node attribute allowed for BaileyAi in the tailnet policy. If any is missing, `tailscale funnel` prints the admin-console link; fix it and run the script again.
- **A clean checkout of `main`** with this PR, and `/opt/lel/current` built from it: run `bash docs/projects/let-em-loose/1092-deploy.sh` first if it is not (the script checks). That also brings a `bbp` with the `claims` verb.
- **Nothing else on Funnel or `tailscale serve`** on BaileyAi. If something is there, the script stops without changing anything.

## Run (on BaileyAi as baileyrd)
```
bash docs/projects/let-em-loose/1645-expose-inbox.sh
```

## What it does
The flow is `expose_run` in `1645-funnel-lib.sh`, tested offline by `1645-funnel-lib.test.sh` (fake hooks: happy path, rerun, a mount failing mid-sequence, a mount that lands but exits non-zero, an unreadable status, failed post-publish checks, a failed unmount, unexpected existing settings, and each credential lookup result).
0. **Read-only pre-flight.** BaileyAi; tailscale running and this node's `*.ts.net` name; the whole Funnel/serve config is either empty or exactly this script's (TCP 443 as HTTPS only, one web host `<name>:443`, the inbox paths each proxied to the same path on `127.0.0.1:8787`, Funnel allowed for that host only); the board's port listens on loopback only; `board.env`'s issuer is absent or already this name; the board is healthy. Anything else stops it before any change.
1. **Guard.** Runs `1092-deploy-board.sh` with `LEL_GUARD_VERIFY=0`: the guard admits `inbox`, `human` and `claims` only.
2. **OAuth.** Appends `MILL_BOARD_ISSUER=https://<name>` to `/var/lib/mill-board/board.env` (never rewrites an existing value), restarts the board and checks its sign-in metadata names that issuer, before anything is public.
3. **Connector credential.** Mints the agent `lel-inbox` (admin role, which `inbox_list` and `inbox_act` require) with one loopback `settings_agent_add` call using the bootstrap admin token, and stores its token in `/var/lib/mill-board/settings/lel-inbox.token` (mill-board, 0600). A rerun keeps it. It mints only when the lookup succeeds and finds neither the agent nor its token file; the lookup is part of the pre-flight, so a failed lookup, an agent without its file, or a file without its agent stops the run before any change, and nothing is rotated.
4. **Funnel.** One mount per path: `/mcp`, `/health` and the OAuth routes. The UI, `/api` and settings are not published.
5. **Verify** over `https://<name>`: the config is exactly this script's, `/health` 200, protected-resource metadata 200, `/mcp` 401, and `/`, `/api/cards`, `/settings` 404.

If a mount or any check in steps 4-5 fails, the script reads the live Funnel status again, removes the inbox paths it finds there (this run's additions, since the pre-flight required an empty config), newest first, and reads it once more. It says nothing is public only when that status is empty; otherwise, or if the status cannot be read, it tells you to run `sudo tailscale funnel reset`. A config that was already in place is never removed by the script.

It then prints the connector steps: in claude.ai, **Settings > Connectors > Add custom connector**, URL `https://<name>/mcp`, **Sign in now**, and paste the `lel-inbox` token (`sudo cat /var/lib/mill-board/settings/lel-inbox.token`).

## Credentials
- The connector uses `lel-inbox` only. It holds the admin role because the inbox ops require it; it cannot reach the secret-bearing settings ops (HTTP only, and `/api` is not on Funnel). Remove or rotate it in the board's Settings to cut the connector off.
- `first-admin.token` is bootstrap only: this script uses it once (or `MB_TOKEN`). Archive it offline or delete it yourself; the script never deletes it.
- A narrower `inbox` capability would need a board code change; it is an open question, not part of this run.

## Undo
`sudo tailscale funnel reset` takes the board off the internet at once. To end every grant as well, stop `mill-board`, delete `/var/lib/mill-board/settings/oauth.json`, and start it again.

## Done when
`inbox_list` on the new connector answers from claude.ai, and `lel_claims` no longer answers "verb refused". Then #1646 (the seeded $0 run) can start.
