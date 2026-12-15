---
category: Changed
changelog: Wheelhouse sends the Let Em Loose inbox_act call through the shared Write path (W5); behaviour unchanged.
---
## 2026-12-14 - Wheelhouse LEL inbox_act on the shared write path W5 (card #1813)

- **Changed:** `inbox_act` is now a `Write::InboxAct` variant, so every Wheelhouse write goes through one closed enum and `Board::write_argv`. `lel/act.rs` still builds the arguments (`rev` fence, `dry_run` first) and `lel/feed.rs` sends the same client argv as before. `inbox_act` joins the golden write calls and the schema drift test against `rusty_mill_board::api::ops()`.
- **Known limitations:** none; no Let Em Loose behaviour changes.
