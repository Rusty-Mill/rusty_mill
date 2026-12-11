---
category: Added
changelog: With `--call-log` set, rusty_orch builder sessions write a private `acp-tools.jsonl` that counts each ACP tool call and its kind, as groundwork for comparing them with the gateway call log (#1382 C2a; capture only, `acp.log` unchanged).
---
## 2026-12-11 - ACP tool-call sidecar
Capture only (D1080; Nano chose capture first). Off unless `--call-log` is set. The file is created new, 0600, never through a symlink; an existing file or any error means no capture and never fails the turn. Each record is an ordinal `n` and a `kind` from the ACP list (else `unrecognized`). No agent text is copied: ids and titles are not persisted. Tool names would need a trusted catalog or their own data-handling decision. At most 4096 records.
