---
category: Changed
changelog: Moved the Mount port design note (virtual_artifacts, Mill Board #1590) into the rusty_fuse docs.
---
## 2026-12-09 - rusty_fuse: mount port design note

- **Added:** `docs/projects/rusty_fuse/mount-port.md`, moved from `baileyrd/rusty_fuse` (docs/mount-port.md, PR 1). Its first consumer is virtual_artifacts (virtualized markdown, Mill Board #1589/#1590).
- **Changed:** Nano ruled that the newer note wins (2026-12-09). WinFsp is the first Windows adapter; ProjFS only if spike #1613 shows no divergence. Recorded as D24 in the rusty_fuse pack DECISIONS, with a superseded-in-part note in `design.md`.
- **Changed:** Nano ruled WinFsp is the default build on Windows (2026-12-09, "WinFsp as the default build"), not feature-gated. Recorded as D25, which reverses D7 for Windows only; open risks are the WinFsp licence (GPLv3 with FLOSS exception) and NIPR/SIPR approvability (Q2, Q15).
