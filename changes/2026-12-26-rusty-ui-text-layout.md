---
category: Added
changelog: rusty_ui gains TextLayout (line breaks, soft wrap, caret position, click hit-test, Up/Down) and TextBuffer::move_to, the second slice of the editable text node.
---
## 2026-12-26 - rusty_ui: TextLayout for editable text (card #1864, slice 2)

- **Added:** `TextLayout` lays a buffer's text out into visual lines over an injected width measure: `\n` and `\r\n` end lines, then soft wrap at spaces (spaces hang; a long word splits by character). It answers which line a caret is on, how far across, which offset a click lands on, and where Up and Down go with a sticky column. `TextBuffer::move_to` puts the caret at such an offset on a step boundary.
- **Known limitations:** Pure model only. The text node that draws the caret and selection, key and IME input, and the clipboard are later slices of card #1864. Width is by `measure`, so shaping, bidi and fallback (T3) are not handled here.
