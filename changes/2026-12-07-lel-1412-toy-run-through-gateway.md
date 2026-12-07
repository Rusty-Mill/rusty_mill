---
category: Changed
changelog: The #1318 toy-run script and its jailed handshake follow #1412 S4: builders get orch's token and reach the model only through the gateway.
---
## 2026-12-07 - LEL toy run goes through the gateway

- **Changed:** `docs/projects/let-em-loose/1318-toy-run.sh` passes `rusty_orch builder run` the flags #1412 S4 made required: `--gateway 127.0.0.1:18412`, `--token-key`, `--token-kid` (default `orch-20261206`) and `--lens-policy` (a minimal `builder.toml` it writes). Orch's state is the builder orch's `~/lel-1412/orch-state`, whose `tokens/revoked.jsonl` the gateway reads (D362 item 9). Pre-flight also checks that the gateway service is active, that the signing key and revoked list exist (stat only), that the gateway's config watches that same revoked list, and that the state holds no earlier run's `builders/` or `wt/`. The default task is `toy-1412`.
  - `1318-acp-handshake.py` builds its `jail.json` like orch now does: `net` to the gateway, `ANTHROPIC_BASE_URL` set, an empty config dir, and no `~/.claude` or resolver root. Its DNS check is replaced by a network check: a literal outside address must be unreachable, and the gateway port must answer 401 to a request without a token. That is refused before the login is used, so nothing is paid.
- **Changed:** After the launch checks, the script prints each builder's end state, candidate and token counts. If no builder stored a candidate, it prints `BUILDER FAIL` and exits non-zero, even after `LAUNCH PASS` (D~lel:1412:toy-run-candidate-check, recorded in #2161). The first gateway run passed its launch checks while both builders failed.
- **Changed:** the handshake's config dir holds a `settings.json` naming the config's model, as orch now writes one (#2161). The handshake stops unless `session/new` reports that model as `currentModelId`. In both 2026-12-07 runs, the adapter ignored `ANTHROPIC_MODEL` and started on its own first model, which 404'd. That is now caught before RUN, for free.
- **Changed:** the toy repo's base commit holds the brief as `INTENT.md` (D352 item 2), which the builder prompt names once #2171 lands. In both runs so far, the builders never saw the brief.
- **Needs:** #2159, so that `builder sessions` accepts the builder orch's state before its first store, and #2161, so that builders get a model.
- **Tests:** No CI covers these host scripts. The network check's node snippet was run against a local 401 server, and against a closed port.
