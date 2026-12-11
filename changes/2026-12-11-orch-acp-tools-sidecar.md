---
category: Added
changelog: rusty_orch builder sessions now write an `acp-tools.jsonl` sidecar of each ACP tool call's id, title and kind, so a later witness can compare titles with the gateway call log (#1382 slice 5 PR C2a; capture only, `acp.log` unchanged).
---
## 2026-12-11 - ACP tool-call sidecar
Capture only (D1080, Nano chose capture first). A failing or full sink is dropped, never failing the turn. The mismatch rule waits for real titles.
