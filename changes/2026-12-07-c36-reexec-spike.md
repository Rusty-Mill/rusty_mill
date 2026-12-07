---
category: Added
changelog: Spike C36 live re-exec with PTY adoption on paper and by measurement (docs only); recommendation is not to build.
---
## 2026-12-07 - C36 live re-exec spike

- **Added:** `docs/projects/mux/SPIKE-C36-REEXEC.md`: mechanism on Linux and Windows, state that must cross, failure modes, size, and measured stop and restart cost (6 to 42 ms stop, 7 to 14 ms restart for 1 to 50 blocks; only running programs are lost).
- **Known limitations:** docs only, one run on one Linux container; Windows and full-scrollback cost not measured.
