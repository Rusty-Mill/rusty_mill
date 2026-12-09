---
category: Changed
changelog: The GUI settings page is drawn in pixels with switches and steppers instead of text cells.
---
## 2026-12-09 - C61 T5b slice B: pixel settings page

- **Changed:** the settings page (card #1540, gui-design D121-D125) is painted by `gui/settings_view.rs` into one pixmap under the strip: sidebar with accent bar and modified dots, title and search box, cards with a switch or a `‹ value ›` stepper, the theme palette swatches, a scrollbar and the key-hint footer. Keys, editing, search, first-run setup and persistence are unchanged (`Settings` still owns them); clicks use the painted boxes, and a click on a stepper's left arrow goes back, elsewhere forward.
- **Removed:** the cell-grid drawing of the page and its cell hit-testing.
- **Known limitations:** a plain stepper stands in for the select, slider, list-with-preview and notice controls until slices C and D use them. Checked as dark and light renders of the painter, not in a live window.
