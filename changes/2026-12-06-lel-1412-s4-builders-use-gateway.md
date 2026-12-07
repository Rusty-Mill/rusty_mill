---
category: Security
changelog: `rusty_orch builder run` reaches its model only through the gateway with orch's token (`--gateway` and the token flags are required); the jail holds no login.
---
## 2026-12-06 - orch: builders reach the model only through the gateway

- **Security:** `rusty_orch builder run` points the jailed Claude CLI at the gateway (Let Em Loose #1412 S4, D362). Nano chose the flag shape on 2026-12-06: a new `--gateway <ip:port>`, required, and `--token-key`, `--token-kid` and `--lens-policy` become required too.
  - `jail.json` gets `net {gateway, listen: 18412}`. The agent's only network is the jail's loopback port, which `lel-jail`'s forwarder connects to the gateway. `ANTHROPIC_BASE_URL` is `http://127.0.0.1:18412`.
  - The token slot's variable is now `ANTHROPIC_AUTH_TOKEN` (was `LEL_TOKEN`, D232 item 2). The CLI sends it as `Authorization: Bearer`, and the gateway checks it and swaps it for the host login.
  - The jail holds no login. The `~/.claude` read root and the session config dir's `.credentials.json` link are removed (D166's root ends, D362 item 6). The config dir starts empty. The resolver read root is removed too, since there is no DNS behind `net`.
  - A builder wall clock whose token would expire mid-run (budget plus 5 min grace past the 4 h cap) is refused before admission.
- **Tests:** The jailed e2e sends a request through the jail's port to a fake gateway, and checks that it carried a JWT bearer and no API key, and that the host's loopback and login are out of reach. `cli_gateway` runs the real `claude` CLI (needs `CLAUDE_TEST_BIN`, so it is ignored in CI) against a mock and checks that every `POST /v1/messages` carries exactly orch's token and no `x-api-key`.
- **Known limitations:** `lel-jail` still gives internet when a `jail.json` has no `net`; orch always writes one now, and the loopback-only default is a follow-up. D362 item 6(iii) still needs the first real builder run through the gateway to pass with no 401. If it fails, a revert PR restores the root. `docs/projects/let-em-loose/1318-toy-run.sh` predates the new flags and is not updated here.
