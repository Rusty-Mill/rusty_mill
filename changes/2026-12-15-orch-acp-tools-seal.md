---
category: Changed
changelog: The rusty_orch builder seals `acp-tools.jsonl` with an end line when the ACP turn ends normally, and orch-bbp can tell a sealed capture from an incomplete one (#1382 C2b groundwork).
---
## 2026-12-15 - ACP tools capture end marker
With `--call-log`, a normally ended ACP turn appends one last line `{"end":true,"records":N}` to `acp-tools.jsonl` (D1133). `orch_bbp::acp::tools_capture_count` returns the count only for a capture whose last line is that seal, whose count matches the records before it, and whose other lines are all ordinal records; anything else is incomplete and must never back a mismatch finding. A failed or capped sink is dropped and never sealed. No names, ids or titles are stored; nothing reads the count yet, so the revived C2b finding (D1126) is the next PR. Existing captures without a seal read as incomplete. No BBP, gateway or flag change.
