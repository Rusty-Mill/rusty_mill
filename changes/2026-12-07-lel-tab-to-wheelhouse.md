---
category: Changed
changelog: The "let em loose" tab code moved from rusty_term into the wheelhouse app; rusty_term exposes a tab seam instead.
---
## 2026-12-07 - Move the LEL tab into Wheelhouse

- **Changed:** the `lel*` modules (about 3,500 lines) and their fixtures moved from `rusty_term::gui` to `wheelhouse::lel` (card #1705 slice 2; Wheelhouse decisions `move-lel-tab`, `tab-seam`). `rusty_term::gui::run_attached` takes a factory for each window's hosted tab, and the seam types are public: `ExternalTab`, `Poster`, `TabKey`, plus the paint types the tab draws with (`Chrome`, `Pixmap`, `Rect`, `icons`, `UiText`, `Weight`). The tab behaves as before. The Mill Board drift test and the affected-crates map follow the fixture's new path.
- **Added:** `wheelhouse` depends on `rusty_json` (the tab parses `inbox_list`) and, on Unix, `libc` (the board feed's `poll`); `rusty_term` no longer depends on `rusty_json`.
- **Known limitations:** `rusty_term` still parses the old `[lel]` keys; wheelhouse reads them from there. Their removal, with a one-release fallback and warning for the new keys, is the next slices. The strip-and-page `lel_shots` look-by-eye test is now page-only.
