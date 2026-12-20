---
category: Changed
changelog: The Orch BBP confined acceptance job now runs `builder run --call-log` against the real gateway (`lelPolicy.callLog`) with a scripted ACP agent: the count note posts only when the gateway forwarded more calls than the agent reported, and the candidate diff digest posts (#1382 stage A).
---
## 2026-12-19 - witness e2e against the real gateway
#1382 stage A, D367 item 4, D1126, D1200. Three new acceptance cases (`builder-witness-count-over`, `-equal`, `-under`) start the real `agentgateway` with orch's key in its JWKS, orch's lens policy and `callLog` on an MCP route over the stdio mock server. The scripted fake `claude-agent-acp` reports N ACP `tool_call`s and makes M `tools/call`s with its token from inside the real `lel-jail`, then submits. They check that the count note posts only for M > N, that the sealed session head and the diff digest post in every case, and that the three outcomes are the only difference. No host, no credential, no model call, no spend. Test and CI wiring only; no product code changes.
