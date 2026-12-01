---
category: Added
changelog: Spike 5 report, idle-terminal memory with and without parking (mux card #286).
---
## 2026-11-30 - Spike 5: idle-terminal memory (mux #286)

- **Added:** `docs/projects/mux/SPIKE-5-PARKING.md` and its harness under `docs/projects/mux/evidence/`. A full 10k-scrollback block is 16 MB live and 0.9 MB parked; an idle shell is 115 KB live and 6 KB parked (C70 does not cap memory today: the 10k scrollback stays in memory); wake is under 150 us for idle and 6-16 ms for a full block.
- **Known limitations:** grid and parser only, not a live server; one run per cell.
