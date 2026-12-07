---
category: Added
changelog: The card dialog unfolds a card's text in place, rung by rung (Title, Summary, Body, Prompt), using the StretchText file from rusty-remind-me.
---
## 2026-12-07 - StretchText card view (#765)

- **Added:** the card dialog opens with a StretchText ladder above the edit boxes: Title, Summary (the `state` line and `summary`), Body (with acceptance, scope, why) and Prompt. The reader unfolds one rung at a time with buttons or the arrow keys. A missing layer says so. Card boxes and the edit boxes are unchanged.
- **Reuse:** `src/stretchtext.js` is rusty-remind-me's component, vendored unchanged (source commit in its first line) and put into the page by `web.rs`. No new fields, no API change.
- **Known limitations:** read-only view; the edit boxes below still show everything. Not deployed.
