---
category: Added
changelog: lel_e2e end-to-end test for `bbp mcp` as a per-session target, a tool agent posting BBP evidence through the gateway (Let Em Loose #1417).
---
## 2026-12-04 - Gateway: bbp mcp as a per-session target, end to end

- **Added:** `lel_e2e` `tests/bbp_gateway.rs` and the `lel_bbp_mcp` example fixture. An orch-minted critic token reaches the real `bbp mcp` claims session through the gateway, launched from its claims (`lel.task`, `lel.lens`, `lel.claim`), and posts cited evidence; the lens policy hides `bbp_put_artifact`, a wrong audience reaches nothing, writes on another claim are refused (`BBP_CLAIM`), and a closed task refuses the session (`BadCredential`). Dev-only, unix-only; lives in the tools-layer `lel_e2e` crate because apps of different families may not depend on each other (ADR-0003).
- **Known limitations:** the gateway lists tools from the target's base child, so that child is `bbp mcp` on a standing task with an unassigned principal (no credential); a catalogue-only mode is asked of Nano. Not deployed.
