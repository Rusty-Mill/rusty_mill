---
category: Changed
changelog: rusty_term no longer knows the "let em loose" settings; it keeps the sections of a hosted tab for the app, so a saved [lel] config works as before.
---
## 2026-12-07 - Hosted-tab config sections pass through

- **Changed:** `rusty_term::config::Config` drops `lel_board_url` and `lel_board_client`. A section none of its own settings live in (anything but the top level, `[colors]`, `[console]`, `[keys]`, `[window]` and `[profile.<name>]`) is kept with its quoted-string keys in `Config::hosted`, without a warning, and `wheelhouse` reads `[lel] board_url` and `board_client` from there (card #1705 slice 3; Nano chose "keep `[lel]`, pass through", 2026-12-07). A saved `[lel]` config needs no change and the settings page save still keeps it verbatim.
- **Known limitations:** a typo'd section name with string values (say `[windw]`) is now kept quietly instead of warned about; a non-string value in an unknown section still warns. This replaces the `[lel]` fallback-and-warning step in the Wheelhouse plan, because no key names changed.
