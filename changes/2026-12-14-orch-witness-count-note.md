---
category: Added
changelog: With `--call-log` set, rusty_orch's witness posts a non-scoring host finding when the gateway forwarded more calls than the agent's ACP session reported (counts only, no tool names; #1382 C2b).
---
## 2026-12-14 - witness: ACP under-report count note
D1126 (name-free count rule). Fires only when every call-log session is sealed and verified and `acp-tools.jsonl` is a sealed capture whose end line matches its records (D1133; #2405), and the forwarded (`allow`) count exceeds the ACP record count. One-directional: more ACP records than forwarded calls is normal. It posts a `finding` (no scoring); the scoring counter evidence waits for a witness credential.
