---
category: Changed
changelog: The #1318 toy-run script and its jailed handshake follow #1412 S4: builders get orch's token and reach the model only through the gateway.
---
## 2026-12-07 - LEL toy run goes through the gateway

- **Changed:** `docs/projects/let-em-loose/1318-toy-run.sh` passes `rusty_orch builder run` the flags #1412 S4 made required: `--gateway 127.0.0.1:18412`, `--token-key`, `--token-kid` (default `orch-20261206`) and `--lens-policy` (a minimal `builder.toml` it writes). Orch's state is the builder orch's `~/lel-1412/orch-state`, whose `tokens/revoked.jsonl` the gateway reads (D362 item 9). Pre-flight also checks that the gateway service is active, that the signing key and revoked list exist (stat only), that the gateway's config watches that same revoked list, and that the state holds no earlier run's builders. The default task is `toy-1412`.
  - `1318-acp-handshake.py` builds its `jail.json` like orch now does: `net` to the gateway, `ANTHROPIC_BASE_URL` set, an empty config dir, and no `~/.claude` or resolver root. Its DNS check is replaced by a network check: a literal outside address must be unreachable, and the gateway port must answer 401 to a request without a token. That is refused before the login is used, so nothing is paid.
- **Tests:** No CI covers these host scripts. The network check's node snippet was run against a local 401 server, and against a closed port.
