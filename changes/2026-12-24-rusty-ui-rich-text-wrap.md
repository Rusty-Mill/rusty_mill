---
category: Added
changelog: rusty_ui rich text first slice: styled spans wrapped into lines (card #1867).
---
## 2026-12-24 - rusty_ui styled-span wrapping (card #1867)

- **Added:** `rusty_ui::{Span, Style, wrap}`: styled spans wrapped to a width over an injected measure function. Breaks at spaces, splits a too-wide word by character, merges neighbours of the same style and drops spaces at a line's end. Pure layout; tests cover wrap, splits, style across a wrap, empty and zero-width input and multibyte text. First slice per Nano's yes (D1259).
- **Known limitations:** no blocks, tables, code, rules or inline images, no drawing and no real font measure wired in; nothing uses it yet. Goldens and the markdown preview acceptance stay open on the card.
