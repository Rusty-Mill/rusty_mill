---
category: Added
changelog: agentgateway-mcp gains a hash-chained MCP call-log core (call_log), not yet wired into the request path (LEL #1382 slice 5).
---
## 2026-12-05 - Gateway MCP call-log core (LEL #1382 slice 5)

- **Added:** `agentgateway_mcp::call_log`, one JSON line per `tools/call` decision (session, `jti`, `sub`, claim, tool, allow/deny, a fixed reason code), each line chained to the previous line's SHA-256 as BBP's #722 framing. `verify` returns the head or fails closed at the first broken, reordered, dropped or torn line. A line never holds arguments, results or the token.
- **Known limitations:** nothing calls it yet. Writing it to disk needs a new gateway setting, and posting the head on the claim needs a BBP carrier; both wait on Nano (D~lel:1382:s5-call-log-core).
