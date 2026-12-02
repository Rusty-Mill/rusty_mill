---
category: Fixed
changelog: Record rusty_term pack decision D430 (C59 client settings overlay location and format), which the mux decision log already cited.
---
## 2026-12-01 - Record rusty_term D430 for the C59 settings overlay

- **Fixed:** the mux decision log's C59 slice 1 row cited `rusty_term D430`, but no such row existed in the rusty_term handoff pack. D430 now records the overlay's location (`overlay.json` beside the config, `$RUSTY_MUX_OVERLAY` overrides), format (the config's own key names, only changed keys), merge rule, readers and writers, as built on PR #2040, tagged `[default]`.
- **Known limitations:** docs only. The go for C59 is taken from PR #2040's own record and was not re-verified.
