---
category: Added
changelog: The mux server parks idle blocks (C22): after ten idle minutes a block's screen is encoded and dropped from memory and rebuilt on its next use.
---
## 2026-12-01 - Mux idle-block parking (C22)

- **Added:** `rusty-mux-server --park-after SECS` (opt-in: off unless given, `0` off). A block untouched that long has its grid and parser encoded (RTCP v6) and dropped; its next call, output, resize, attach or archive rebuilds it. Spike 5 measured 16 MB live to 0.9 MB parked for a full 10,000-line scrollback and about 110 KB to 5 KB for an idle shell.
- **Added:** `Grid::scrollback_max()` and `Grid::set_shell_phase()` in `rusty_term_core`, public, so a wake restores the scrollback cap and the shell phase the checkpoint leaves out.
- **Known limitations:** the parked bytes stay in memory (on disk the store seals them, C28 slice 1, PR #2052). No `park`/`wake` audit entry yet (C23, PR #2050). Windows is not tested. A parked block's wake costs 6 to 16 ms for a full scrollback, under 150 us for an idle shell.
