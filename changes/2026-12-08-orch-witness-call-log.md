---
category: Added
changelog: rusty_orch can verify a builder token's gateway call log and post its head and denials on the claim as host findings (#1382 slice 5 PR C, not yet wired to a flag).
---
## 2026-12-08 - orch witness: call-log verifier and finding posting

- **Added:** `rusty_orch::builder::witness` reads `<callLog>/<jti>/*.jsonl` and `.head` with its own hash-chain verifier (D102), and posts one head note per MCP session (sealed, unsealed or broken) and one note per denied call as `bbp finding`s, with deterministic ops so a retry replays. Symlinked logs are refused, and a refusal that BBP answers on a zero exit is reported, not swallowed.
- **Known limitations:** Not called from `builder run` yet: the `--call-log` flag is ask-first and waits on Nano. The ACP `session/update` mismatch evidence is a later PR (Q92). `route.jsonl` is not read.
