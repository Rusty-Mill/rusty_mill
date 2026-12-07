# #1382 orch-minted tokens: slice plan

Card #1382 (bbp_factory, M3): orch mints a short-lived token scoped to the lens and claim for every
agent session it launches; the jailed agent reaches tools only through the gateway with it; witness and
gateway digests post on the claim.

Status: **draft, 2026-11-27.** No new design. The behaviour is approved in `726-sandbox-design.md`
(D180; O3 default = D183), approved but still on open PR #1873, not on main,: §2 token, §9.4 gateway-only egress, §9.6 witness, §10 build order,
§11 ask-first. That approval satisfies D25 for #1382, so this file only cuts the work into slices and
lists the deltas. Crate placement is D209; build order is D212. The plan takes no D or Q number of its own.

**Build order.** §10 puts #1382 last, and the card waits on #1318, #1378 and #1379. Nano confirmed it
(D212, 2026-11-27): only this plan merges now; code starts when #1375–#1379 land, and each slice
below still waits on its own listed dependencies.

## 1. What exists

| Piece | Where | State |
|---|---|---|
| ES256/RS256 JWT check against a file JWKS, pinned algorithms, audience list | `agentgateway-auth` `file_jwks.rs` | merged |
| Tool filter by regex and CEL over `jwt.*` on list and call | `agentgateway-mcp` `gate.rs`, `rules.rs` | merged |
| `jail.json` `token` {`file`, `var`} slot; token file kept outside every root | `orch-jail` `spec.rs` (D107) | merged |
| No token in v0 builder launches until #1382 | D187 item 5 | merged |
| `jsonwebtoken` 11.0.0 with `rust_crypto` (p256), `Jwk::from_encoding_key` | `vendor/jsonwebtoken` | merged |
| Session bound to `(iss, sub)` | #1375, PR #1877 (on #1873) | open |
| Lens policy files and `lel.policy` digest check | #1378 | backlog |
| Sandbox fs/shell server | #1379 | backlog |
| Builder launch through `lel-jail` | #1318 | backlog |

## 2. Slices

Each is one small PR with a change fragment, stacked where dependent. Slices 1, 3 and 4 are
security-sensitive (tokens, keys, egress) and get independent review (CONTRIBUTING).

1. **`orch-token` crate, sans-IO** (D209). `Claims` (§2 table: `iss`, `aud`, `sub`, `jti`, `iat`, `exp`,
   `lel.project`, `lel.task`, `lel.claim`, `lel.lens`, `lel.role`, `lel.policy`, `lel.grants`), with
   illegal states refused at construction (empty ids, `exp` before `iat`, role other than
   `builder`/`critic`). `lifetime(budget) -> Duration` = budget + 5 min, capped at 4 h.
   `policy_digest(bytes)` = sha256 hex. `mint(&Claims, &SigningKey) -> Result<String>`: ES256, header
   `kid`. `jwk(&SigningKey) -> Jwk` for the gateway's JWKS. The caller passes `now` and the 128-bit
   `jti`, so the crate does no clock or random I/O. Tests: round trip with `jsonwebtoken::decode`
   under the gateway's settings (ES256 only, `aud = lel-gateway`); wrong `aud`, expired, unknown `kid`
   and an HS256 header are refused; the cap holds; policy digests use test fixtures until #1378.
2. **orch-bbp writes the token** (after #1318). At builder launch: read the key file, mint, write the
   token to a 0600 file outside every `jail.json` root, fill the `token` slot. Never log the token;
   log `jti` and `sub` only. Replaces D187 item 5's "no token". Test: the written `jail.json` passes
   `JailSpec::resolve`, and the token file is outside every root.
3. **Revocation** (gateway). orch appends `{jti, exp}` to `revoked.jsonl` when the claim settles or the
   session is dismissed; the gateway reloads the file on change, refuses those tokens and fires the
   #1377 `session_ended` hook for their sessions. Entries past `exp` are ignored and can be pruned.
   **Ask-first:** the gateway needs a new config field naming the file, which is public API under §11
   but missing from §11's list. This slice brings it to Nano through the expert before any code.
   *Answered:* Nano approved `lelPolicy.revoked` and a `rusty_mcp_server` call to end a revoked
   token's sessions, failing closed (DECISIONS.md D249); implementation defaults are D250.
4. **End-to-end** (after #1378, #1379, #1412's egress). A toy agent in `lel-jail` with a minted token:
   a tool call through the gateway succeeds; the same call with no token, a wrong-`aud` token, an
   expired token and a revoked token is refused; a direct connection to any other address fails
   (gateway-only egress, §9.4). The harness is a test crate that depends on both orch-token and the
   gateway, so neither imports the other (D102). This is the card's "Done when".
5. **Witness on the claim** (host, with #1412 item 6). After the session, post the upper-layer diff
   digest and the gateway call-log head (hash-chained, #722) on the claim as non-scoring messages;
   post denials and out-of-scope writes at once; a mismatch with ACP `session/update` posts as `cited`
   evidence in the `counter` direction, citing the call-log artifact (D183). No BBP schema change; if
   one turns out to be needed, it is ask-first.

   **Call-log contract** (gateway `lelPolicy.callLog`, D365,
   D366, D~lel:1382:s5-call-log-key-unavailable). orch reads these files with its own verifier (D102):
   - **Layout.** `<callLog>/<jti>/<session>.jsonl` per MCP session, created at the session's first
     `tools/call`, mode 0600, never resumed; `<callLog>/<jti>/<session>.head` written when the session
     ends; `<callLog>/route.jsonl` for decisions no proven session owns. `jti` and session ids are
     `[A-Za-z0-9_-]{1,128}`; anything else goes to `route.jsonl`.
   - **Line.** One JSON object per `tools/call` decision, keys in this order: `prev`, `seq`, `ts_ms`,
     `session`, `jti`, `sub`, `claim` (`lel.claim`), `tool` (at most 256 bytes), `decision` (`allow` or
     `deny`), `reason`. `session`, `jti`, `sub` and `claim` are strings or `null`. Never arguments,
     results or the token.
   - **Chain.** `prev` is the lowercase SHA-256 hex of the previous line's bytes without its newline;
     the first line's `prev` is 64 `0`s; `seq` counts from 0. A line without a trailing newline is a
     torn write and breaks the chain.
   - **Head file.** `{"count":N,"head":"<hex>"}` and a newline: the number of lines and the SHA-256 of
     the last one (64 `0`s when empty). Written by temp file and rename after syncing the log. A
     session file with no head file is unsealed.
   - **Reasons.** `ok` (allow); denials `no_session`, `not_permitted` (`mcpAuthorization`),
     `unknown_tool`, `rules`, `no_lens`, `stale_policy`, `lens`, `not_exposed`, `guardrail`, `identity`.
     Refusals made before MCP go to `route.jsonl` only, with `session` null, one line per `tools/call`
     in a JSON-RPC body (at most 64 per batch): `no_token`, `bad_token`, `key_unavailable` (the
     `jwtAuth` signing keys couldn't be fetched, 503) (identity fields null, as the token wasn't
     verified), `revoked`, `revocation_unavailable`, `no_jti`, `ext_authz` (identity from the verified
     token). Other requests (`tools/list`, a body that isn't JSON-RPC) aren't logged, and neither are
     rate-limit refusals (429), bodies over a size limit (413, including `extAuthz.includeBody`) or
     unreadable verified claims (500).
   - **Fail closed.** An untrustworthy directory or a broken `route.jsonl` stops startup. An allow line
     is flushed before the call is forwarded; a session whose file can't be written is refused from
     then on, and a route whose `route.jsonl` can't be written refuses every call until restart.

## 3. Deltas from the design

- **Revocation config field** (slice 3): ask-first, not listed in §11. Answered by D249 (fail closed).
- **No keygen code.** The key is a P-256 PKCS#8 PEM made with `openssl genpkey -algorithm EC
  -pkeyopt ec_paramgen_curve:P-256`; orch derives the JWKS entry with `jwk()`. Writing the key file on
  BaileyAi is a §11 host write and needs Nano's yes, given as a paste-ready prompt.
- **Dependency line.** The workspace table declares `jsonwebtoken = "9"`, which resolves to 9.3.1, not
  the vendored 11.0.0 (`Cargo.lock` holds 9.3.1, 10.4.0 and 11.0.0). So `orch-token` must not inherit
  the workspace entry; it declares `jsonwebtoken = { version = "11", default-features = false,
  features = ["rust_crypto", "use_pem"] }`, exactly as `agentgateway-auth` and `rusty_mcp_middleware`
  do. That adds no new package to the lock file. Changing the workspace entry is a dependency bump, so
  it is left alone here.
- **Slice 4 split** (D298, [default]): 4a, the gateway/token end-to-end without the jail, lands now in the
  test-only `crates/tools/lel_e2e` (tools layer, since the layer check forbids cross-family apps
  dependencies); 4b adds the jailed toy agent and the egress check after #1412's egress (PR #2013) merges
  and is the card's "Done when".
- **Slice 4b** (2026-12-05): `lel_e2e`'s `jailed_agent` suite. The real `lel-jail` runs the toy agent
  (the test binary again) with orch's token slot and `net` at the real gateway; CI's orch BBP acceptance
  job runs it under `LEL_TEST_CGROUP`, where it can't skip. The suite's one `unsafe` block places fds
  3 and 4 in `pre_exec` as the mux does, so the crate's `unsafe_code` lint is `deny`, not `forbid`.
