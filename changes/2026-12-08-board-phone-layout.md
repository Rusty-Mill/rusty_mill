---
category: Added
changelog: Mill Board shows one column at a time on a phone, with a column switcher and a Move to picker on each card.
---
## 2026-12-08 - Mill Board phone layout

- **Added:** at 760 px and narrower the board shows one column at a time. The colour strip becomes the switcher, with each column's count, and remembers the column you chose. Each card carries a Move to picker, so a card moves in two taps without drag and drop. Buttons, inputs and pickers are at least 44 px tall.
- **Known limitations:** desktop layout is unchanged. The browser check (`tests/ui/phone.mjs`) is manual, like the other UI checks; Nano still needs to try it on an iPhone.
