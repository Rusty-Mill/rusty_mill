---
category: Added
changelog: rusty_ui gains TextField and TextKey, the editable text node: key, click and clipboard input over a TextBuffer, drawn with a selection and caret.
---
## 2026-12-26 - rusty_ui: TextField, the editable text node (card #1864, slice 3)

- **Added:** `TextField` keeps a `TextBuffer` and the column Up and Down aim for. The host calls `type_text`, `key(TextKey, extend, width, measure)` and `click`, and moves strings through `copy`, `cut` and `paste`, so it owns the real clipboard. `view` draws the field as a node tree: the text wrapped by `TextLayout`, the selection as an accent bar with its text in `on_accent`, a caret when focused, and one hit and focus target when given an id.
- **Known limitations:** IME composition (the preedit string and its candidate window), the gallery's text inputs and scrolling a field taller than its box are later slices of card #1864. Selected line breaks are not drawn as a highlight past a line's end.
