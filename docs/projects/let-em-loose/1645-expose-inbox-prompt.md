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
0. **Read-only pre-flight.** BaileyAi, tailscale running, this node's `*.ts.net` name, the current Funnel config (empty, or exactly this script's), `board.env`'s issuer (absent, or already this name) and a healthy board on `127.0.0.1:8787`.
1. **Guard.** Runs `1092-deploy-board.sh` with `LEL_GUARD_VERIFY=0`: the guard admits `inbox`, `human` and `claims` only. All of that script's checks run again; files change only if they differ.
2. **OAuth.** Appends `MILL_BOARD_ISSUER=https://<name>` to `/var/lib/mill-board/board.env` (never rewrites an existing value), restarts the board and checks its sign-in metadata names that issuer. This happens before anything is public.
3. **Funnel.** One mount per path, each to the same path on the loopback board: `/mcp`, `/health` and the OAuth routes. The UI, `/api` and settings are not published.
4. **Verify** over `https://<name>`: `/health` 200, protected-resource metadata 200, `/mcp` 401 (asks for sign-in), and `/`, `/api/cards`, `/settings` 404.

It then prints the connector steps: in claude.ai, **Settings > Connectors > Add custom connector**, URL `https://<name>/mcp`, **Sign in now**, paste one of this board's admin tokens.

## Undo
`sudo tailscale funnel reset` takes the board off the internet at once. To end every grant as well, stop `mill-board`, delete `/var/lib/mill-board/settings/oauth.json`, and start it again.

## Done when
`inbox_list` on the new connector answers from claude.ai, and `lel_claims` no longer answers "verb refused". Then #1646 (the seeded $0 run) can start.
