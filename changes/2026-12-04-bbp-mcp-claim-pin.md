---
category: Added
changelog: `bbp mcp` claims sessions accept `BBP_CLAIM`, pinning writes to one claim (Let Em Loose #1417, O1 a).
---
## 2026-12-04 - bbp mcp: pin a claims session's writes to one claim

- **Added:** `BBP_CLAIM` on a `bbp mcp` claims session refuses (`Forbidden`) evidence on another claim, a new claim, and a candidate for another claim; diffs, sources and reads stay task-wide. Approved by Nano with the #1417 design (O1 a), so the gateway can scope a session to its token's `lel.claim` (D101).
- **Known limitations:** nothing sets it yet; the gateway target and end-to-end test come in the next slice. A stage-mode task refuses it at start.
