---
category: Added
changelog: rusty_ui has TextArea, a multi-line plain-text editor widget with caret, selection and scrolling.
---
## 2027-01-01 - rusty_ui: TextArea

- **Added:** `TextArea` and `Motion`, over `TextBuffer` and `TextLayout`, drawing only the visible lines (cards #1864, #2059).
- **Known limitations:** no word movement or drag selection; the whole text is re-wrapped on each edit; glyphs the built-in font lacks are not drawn properly.
