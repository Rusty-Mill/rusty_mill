---
category: Added
changelog: Early token revocation for Let Em Loose: orch lists each ended builder session's token in `revoked.jsonl`, and the gateway's new `lelPolicy.revoked` refuses listed tokens and ends their MCP sessions, failing closed.
---
## 2026-11-28 - Let Em Loose: revoked tokens are refused and their sessions end

- **Added:** `lelPolicy.revoked` in rusty_agent_gateway (Let Em Loose #1382 slice 3, D249, D250). It names orch's revoked-token list, one `{"jti": "<hex>", "exp": <unix secs>}` line per token.
  - A listed token is refused with `401 invalid_token`, right after `jwtAuth` verifies it. A token with no `jti` is refused too on such a route, since it could never be revoked.
  - The gateway re-reads the list within about a second of a change. It then revokes each newly listed token in the MCP handler: the sessions that token opened or used end, closing their per-session upstreams and stdio children, and it can open or resume no session afterwards, even from a request admitted before the revocation. Another token for the same subject keeps its own sessions.
  - **It fails closed.** A missing or malformed list stops startup. One that breaks or disappears later answers `503` to every token on the route until it reads cleanly again.
- **Added:** `HttpHandler::revoke` in rusty_mcp_server. It revokes one credential (a token's `jti` with its `iss`, else its whole claims): every classic session it opened or sent a request on ends, as a `DELETE` would, and from then on it can neither open nor resume a session. The gateway uses it for revoked tokens.
- **Added:** rusty_orch builder sessions revoke their token when they end, however they end. Before removing the token file, the guard appends the token's `jti` and `exp` to `<state>/tokens/revoked.jsonl`. `acquire` creates that list empty, so a gateway can point at it before anything is revoked. Only `jti` and `exp` are written, never the token.
- **Known limitations:** The list is only appended to; nothing prunes expired lines yet, which the gateway handles fine. A call already running outside any session when its token is revoked finishes. Nothing in the jail uses the token yet (slice 4, #1412).
