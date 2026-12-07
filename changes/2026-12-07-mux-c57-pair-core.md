---
category: Changed
changelog: "The pairing settings and consent text moved out of the TUI so the GUI can share them (C57 slice 4a)."
---
## 2026-12-07 - C57 pairing, slice 4a: shared pairing core

- **Changed:** `Settings` (the `RUSTY_MUX_PAIR_*` environment, the `rusty-mux-ctl pair ... --yes` call), `principal_ok` and `consent` moved from `rusty_mux_tui::pair` to `rusty_mux_script::pair`, re-exported as `rusty_mux_client::pair`. The TUI re-exports `Settings` and behaves as before. No wire change, no new dependency, no lockfile change.
- **Why:** the GUI overlay (slice 4b) and ssh-based remote minting (slice 5, Nano's choice 2026-12-07) need the same core.
- **Also:** pack Q134 (enrollment preface vs. wire value) and Q135 (GUI QR rendering) recorded as open.
