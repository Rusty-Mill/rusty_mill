---
category: Added
changelog: Wheelhouse's Mill Board tab can post a comment from the open card (kind, resolves, Enter sends, Esc discards).
---
## 2026-12-15 - Wheelhouse writes W2: comment from the card detail pane

- **Added:** in an open card, Enter starts a comment. Up and Down pick note, question, decision or blocker; Left and Right pick the open question or blocker it resolves; Enter sends one `card_comment`, Esc discards. The draft stays until the board accepts it, a refusal is shown as the board said it, and after a write the card is read again. Never resent. The tab asks `board_whoami` once and offers no compose box to a credential that cannot comment. Card #1810, D1130.
- **Changed:** Enter in an open card no longer closes it; Left does.
- **Known limitations:** no paste, no caret movement inside the draft, and visual frames wait for the design expert.
