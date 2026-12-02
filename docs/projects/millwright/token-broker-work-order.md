# Work order: GitHub App token broker v1

Implements [token-broker-design.md](token-broker-design.md) (approved 2026-12-02, `token-broker-approved` in DECISIONS.md). Not startable until Nano approves the **Ask-first** list below. The broker is switched on only after the g1 ruleset change is live and test E has run; building is not gated on that.

## Goal
One small service that returns a 1 h, one-repo GitHub App installation token to a cloud session that presents a valid bearer. v1: family `claude`, repo `Rusty-Mill/rusty_mill`.

## Ask-first (Nano approves before any code)
1. New crate `crates/apps/rusty_token_broker` (name proposed; layer `apps`).
2. Dependencies, all already in the workspace, none new:
   - `rusty_http` + `rusty_serve` (blocking HTTP/1.1 server, one thread per connection, bounded head/body/idle/connections). Chosen over `rusty_axum` (async, heavier) for a 3-route service.
   - `ring` 0.17 (workspace) for RS256 signing: `RsaKeyPair::from_pkcs8` + `RSA_PKCS1_SHA256`. `rusty_rsa` and `rusty_pk` cannot sign (`rusty_rsa` explicitly refuses private-key operations), so signing is new work and must not be hand-rolled. Alternative: vendored `jsonwebtoken` (`rust_crypto`); `ring` is smaller.
   - `rusty_tls` `TlsAcceptor` (sync) for TLS, wrapped over `rusty_serve`'s transport if it allows, otherwise a platform-provided TLS terminator in front. The builder reports which in the PR; if `rusty_serve` cannot take a TLS stream without changing it, stop and ask (Q76-style gate). **Resolved (Nano approved the `rusty_serve` change, 2026-12-02):** `rusty_serve` gained `Server::with_accept_wrapper`, and the broker terminates TLS itself through it; an external terminator stays allowed.
   - Client calls to `api.github.com`: `rusty_http` sync client over `rusty_tls` (same ask as Q76 for orch; here it is the broker's own dependency).
   - Config and JSON: use whatever TOML/JSON crates the workspace already pins; list them in the PR. No new third-party crate.
3. Hostname, host and operator: TBD (Nano). The crate does not need them; deployment does.
4. Allowlist change on the cloud environment for the hostname, and the setup-script change for the client helper.

## Behaviour
Routes: `POST /v1/token`, `GET /healthz`. Everything else 404; wrong method 405.

`POST /v1/token`, header `Authorization: Bearer <b>`, JSON `{"repo":"owner/name","agent":"<label>"}` (`agent` 1-40 chars `[A-Za-z0-9._-]`, log label only). Body limit 1 KiB, content type `application/json`, unknown fields rejected.

Check order, first failure wins: kill switch (503 `disabled`) -> bearer (401 `bad_bearer`, constant-time hash compare) -> body (400 `bad_request`) -> repo allowlist, case-insensitive exact match (403 `repo_not_allowed`) -> hourly cap (429 `rate_limited`, `Retry-After`) -> live cap (429 `token_cap`, `Retry-After`) -> GitHub mint (502 `github_error`).

Mint: sign an RS256 JWT (`iat` = now-60 s, `exp` = now+9 min, `iss` = app id), call `POST /app/installations/{installation_id}/access_tokens` with `{"repositories":["<name>"],"permissions":{"contents":"write","pull_requests":"write","checks":"read","metadata":"read"}}` (permissions from config, never from the request). Return `{"token","expires_at","repo","permissions"}` with `expires_at` as GitHub returned it. Timeout 10 s, no retry. Any GitHub or network failure maps to 502 and never leaks GitHub's body.

Limits: 30 mints per bearer in a sliding hour; 10 live tokens per bearer (live = minted and `expires_at` in the future). Only successful mints count. In memory; a restart resets them (accepted). Kill switch: a file whose existence returns 503 on mints, checked per request.

Config (TOML, mode 0600 checked at start; the process refuses to start on a bad file, missing or unreadable PEM, only one of `tls_cert_path`/`tls_key_path`, a TLS key that is group- or world-accessible, unreadable, or not matching its certificate, `behind_tls_terminator = true` together with the TLS paths, a bearer with an unknown family, overlapping windows, or an empty repo list):
```toml
listen = "127.0.0.1:8443"   # a non-loopback address is refused unless TLS is configured or behind_tls_terminator = true
# tls_cert_path = "/etc/token-broker/tls.crt"   # PEM chain, leaf first; set with tls_key_path or not at all
# tls_key_path = "/etc/token-broker/tls-key"    # PEM (PKCS#8, PKCS#1 or SEC1), mode 0600 like the App key
behind_tls_terminator = false   # only for an external terminator; refused together with the tls_* paths
kill_switch_file = "/etc/token-broker/disabled"
audit_log = "/var/log/token-broker/audit.jsonl"
[apps.claude]
app_id = 123456
installation_id = 7890123
key_path = "/etc/token-broker/claude.pem"
permissions = { contents = "write", pull_requests = "write", checks = "read", metadata = "read" }
repos = ["Rusty-Mill/rusty_mill"]
[[bearers]]
name = "cloud-env-1"
sha256 = "<hex of sha256(bearer)>"
family = "claude"
valid_from = "2026-12-02T00:00:00Z"
valid_to = "2027-03-02T00:00:00Z"
```
Config is read at start; changing it needs a restart (SIGTERM drains in-flight requests). The bearer is 32 random bytes, hex.

Audit: one JSON line per mint or refusal after the check order starts: `ts` (RFC3339 UTC), `bearer` (name, or `unknown`), `repo`, `agent`, `result` (code), `token_sha256_8`. Never the token or the bearer. If the audit write fails, fail closed: 503 `audit_unavailable` and no mint. Forwarding off-host is deployment work, not crate work.

`/healthz`: 200 `{"ok":true}`; no config or state details.

## Out of scope
Board checks, revoke endpoint, other families or repos, the client helper (separate small PR after the broker works), deployment units, ruleset and test E.

## Tests
Use an injectable GitHub base URL (config field `github_api`, default `https://api.github.com`, only overridable in tests) and a fake GitHub. Assert, per case, status and JSON body:
- each error code in the check order, and that an earlier check wins over a later one (disabled + bad bearer = 503);
- allowlist case-insensitivity, unknown fields, oversize body;
- the mint request sends `repositories` and `permissions` exactly from config; response `repo` and `permissions` match;
- sliding-window hourly cap and live cap with an injected clock; failed mints do not count;
- bearer window (`valid_from`/`valid_to`) and rotation overlap;
- startup refusals listed above;
- TLS: a real TLS mint request to the binary on a non-loopback `listen`, the client trusting only a throwaway self-signed certificate (`tests/tls.rs`); plain HTTP or garbage on the TLS port gets no HTTP answer and does not stop the server; half-configured TLS is refused;
- audit line for success and refusal; the token and bearer never appear in the audit, stdout or stderr output;
- audit write failure returns 503 and mints nothing;
- JWT claims (`iat`, `exp`, `iss`) and RS256 signature verified with the matching public key.

## Done when
`cargo test -p rusty_token_broker`, the repo's CI for the affected scope, and clippy pass; a change fragment is added; the PR is opened for `dottiusmaximus` review (security-sensitive: independent review). No card until the Ask-first items are approved. Agents do not merge.
