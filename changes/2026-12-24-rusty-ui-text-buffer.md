---
category: Added
changelog: rusty_ui TextBuffer, first slice of the editable text model: caret, selection and undo over UTF-8 (card #1864).
---
## 2026-12-24 - rusty_ui TextBuffer (card #1864)

- **Added:** `rusty_ui::TextBuffer`: text with a caret, a selection anchor and undo and redo. The caret steps by characters (a `\r\n` pair is one step), `home` and `end` stay on the caret's line, and typing replaces the selection. Pure state with no drawing; tests cover multibyte text, CRLF, empty text and the boundaries. Nano's yes to a small first slice of each SDK card.
- **Known limitations:** no text node, wrapping, word or line moves, IME or clipboard yet, and nothing uses it; the overlap with #1799 S0 and S1 is not resolved.
