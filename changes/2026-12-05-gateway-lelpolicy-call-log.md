---
category: Added
changelog: Gateway `lelPolicy.callLog` writes a hash-chained log of every MCP tools/call decision, per token and session, failing closed (LEL #1382 slice 5).
---
## 2026-12-05 - Gateway `lelPolicy.callLog` (LEL #1382 slice 5)

- **Added:** `lelPolicy.callLog`, an absolute directory. Each MCP session's `tools/call` decisions go to `<jti>/<session>.jsonl` as a hash-chained line (allow or deny with a fixed reason code, never arguments or the token), sealed with `<session>.head` when the session ends; calls with no session go to `route.jsonl`. An allow line is flushed before the call is forwarded.
- **Security:** fails closed. A missing, symlinked, unwritable, shared or policy-nested directory, or a broken `route.jsonl`, stops startup; a call whose line can't be written is refused, and so is the rest of its session (or route). With `callLog` set, stateless `tools/call` is refused (`no_session`).
- **Added:** `LensPolicies::check` names why a lens refused a call; `agentgateway_mcp::CallLogs` keeps the files.
- **Known limitations:** HTTP-layer refusals (no or bad token, revoked, `extAuthz`) are not logged yet; that is the next PR. Nothing reads the log yet: orch's witness comes after.
