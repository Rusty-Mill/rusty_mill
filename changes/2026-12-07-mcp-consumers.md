---
category: Added
changelog: `docs/mcp-consumers.md` lists every consumer of the MCP crates and the routine for bringing them to each release.
---
## 2026-12-07 - MCP consumer list and release routine

- **Added:** `docs/mcp-consumers.md`: the 12 in-repo consumers of the MCP crates and the two outside ones (`rusty-remind-me` on `libs-2026.10.0`, `rusty_attest` on `libs-2026.11.0`), each with its pin and whether it is current, and the steps the crates' owner runs after each release (Mill Board #1676).
- **Known limitations:** `rusty-remind-me` moves to `libs-2026.12.0` in its own PR; `rusty_attest` waits while its project is paused.
