---
category: Added
changelog: docs/mcp/BASELINE.md records the MCP spec revision, Skills extension, crate versions and git head, with a script that flags drift (#1751).
---
## 2026-12-13 - Rusty MCP baseline record

- **Added:** `docs/mcp/BASELINE.md` states the MCP spec revision (2026-07-28), the Skills extension (SEP-2640), the MCP crate versions and the git head they were verified at.
- **Added:** `crates/libs/protocol/rusty_mcp/scripts/check-baseline.sh` fails when the spec revision, extension id or a crate version in the record differs from the source.
- **Known limitations:** the script is not wired into CI and does not check the git head, which moves with every merge.
