---
category: Added
changelog: Mill Board MCP tools carry `readOnlyHint` and `destructiveHint`, so a client can tell reads from writes.
---
## 2026-12-14 - Mill Board says which tools only read

- **Added:** every Mill Board MCP tool now declares `readOnlyHint` and `destructiveHint`. Tools that
  change nothing are read-only; tools that only add something (a card, a milestone, evidence) are not destructive; everything else,
  including approvals, is destructive. A new tool is destructive until it is listed.
- **Known limitations:** `idempotentHint` and `openWorldHint` are not set. The hints are advice to
  the client; the board's own capability checks are what enforce access.
