---
category: Added
changelog: Let Em Loose design for calibration that acts (#1397): a read-only `rusty_orch calibrate` report and versioned confidence rules Nano approves.
---
## 2026-11-30 - Let Em Loose calibration design (#1397)

- **Added:** design for turning recorded claim outcomes into one Nano-approved change to the confidence rule, applied as a versioned claims config to tasks opened afterwards, so old logs replay unchanged. Nano approved the design with Q80 a (any approved rule change closes the card) and Q81 a (claims opens held to the approved rule); build defaults recorded.
- **Known limitations:** docs only; proposals need real outcomes from #1322.
