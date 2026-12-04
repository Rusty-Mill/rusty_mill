---
category: Security
changelog: rusty_mcp_server binds resumable reply streams to the principal that opened them; another principal, or none, resuming by `Last-Event-ID` gets 404 (#1625).
---
## 2026-12-04 - Resumable MCP streams are bound to their principal

- **Security:** `rusty_mcp_server` records the owner (`iss` and `sub` of the verified claims, else the whole claims) on each resumable reply stream when it starts. A `GET` with `Last-Event-ID` under any other principal, or with none, gets the same `404` "unknown or expired stream" as an unknown id, so a leaked stream id no longer replays another principal's replies. Streams opened without auth stay resumable without auth. Card #1625, follow-up to #1375 (D180).
- **Known limitations:** a revoked token whose subject owns a stream can still resume it within the stream's lifetime; revocation ends sessions, not streams.
