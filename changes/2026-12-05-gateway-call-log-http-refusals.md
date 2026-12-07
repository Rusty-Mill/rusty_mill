---
category: Added
changelog: Gateway `lelPolicy.callLog` also logs tool calls refused before MCP (no or bad token, revoked, extAuthz) to route.jsonl (LEL #1382 slice 5).
---
## 2026-12-05 - Gateway call log records refusals before MCP (LEL #1382 slice 5)

- **Added:** with `lelPolicy.callLog`, a `tools/call` refused by `jwtAuth` (`no_token`, `bad_token`, or `key_unavailable` when its signing keys cannot be fetched), the revoked-token list (`revoked`, `revocation_unavailable`, `no_jti`) or `extAuthz` (`ext_authz`) is a deny line in `route.jsonl`. Only that file: a caller without a valid token can never write into a session's file, whatever `Mcp-Session-Id` it sends. Arguments are never logged; at most 64 calls of a batch. An `extAuthz` denial logs the caller's request, never the authorizer's reply. Rate-limit (429) and over-size (413) refusals are not logged.
- **Changed:** `serde_json` moves from a dev-dependency of `agentgateway` to a dependency (already in its tree through `agentgateway-mcp`).
