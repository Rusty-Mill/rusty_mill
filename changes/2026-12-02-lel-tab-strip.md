---
category: Added
changelog: rusty_term GUI strip gains a client-local "let em loose" tab that shows the LEL body under the strip; the inbox stays empty until the board feed lands.
---
## 2026-12-02 - LEL strip tab (card #1416, slice 2)

- **Added:** a "let em loose" tab after "+" in an attached window's strip (gui-design D103). Selecting it shows `lel_view` under the strip; selecting a session tab or "+" leaves it (D104). Up/Down move the inbox selection, Esc does nothing and the prefix still works (D105). Clicks, wheel, mouse reports and focus-follows-mouse reach no block while it is open. It stays usable offline: it is the client's own page.
- No board feed yet: the inbox reads "Nothing needs you" until the spawn glue (slice 3).
