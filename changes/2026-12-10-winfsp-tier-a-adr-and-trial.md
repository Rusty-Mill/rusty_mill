---
category: Added
changelog: ADR-0014 (proposed) classifies the WinFsp driver as Tier A for rusty_fuse, plus a read-only Windows preflight script and trial plan (#1590).
---
## 2026-12-10 - WinFsp Tier A paperwork and Windows trial scripts (#1590)

- **Added:** `docs/adr/0014-winfsp-tier-a-driver.md` (Accepted by the owner 2026-12-10): Tier A terms, licence fit against WinFsp's FLOSS exception, conditions before code lands. `spikes/winfsp_trial/` holds `preflight.ps1` (read-only evidence collector) and `editor-save.ps1` (write-path checks for a mount), with a README.
- **Known limitations:** no WinFsp code and no adapter crate: the ADR was Accepted but is not merged yet. Scripts are untested on Windows; Nano runs the trial. NIPR/SIPR approvability is not decided by this change.
