---
category: Added
changelog: With `--call-log` set, rusty_orch builder sessions write a private `acp-tools.jsonl` of ACP tool-call ids and `mcp__server__tool` names, so a later witness can compare them with the gateway call log (#1382 C2a; capture only, `acp.log` unchanged).
---
## 2026-12-11 - ACP tool-call sidecar
Capture only (D1080; Nano chose capture first). Off unless `--call-log` is set. The file is created new, 0600, never through a symlink; an existing file or any error means no capture and never fails the turn. Only identifier-shaped values persist: a plain `id`, a `title` that is exactly `mcp__<server>__<tool>`, and a `kind` from the ACP list (else `unrecognized`); everything else is `null`. At most 4096 records.
