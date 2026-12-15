---
category: Added
changelog: Wheelhouse's Mill Board tab can move the open card to another column, with a confirm and the card rev as if_rev; the board decides and its refusal is shown.
---
## 2026-12-14 - Wheelhouse Move (W3, card #1811)

- **Added:** in an open card, Up and Down choose a column, Right asks "Move #n to Column?", and the confirmed move goes out as one `card_move` with the `rev` Nano saw as `if_rev` (the board's fence, #1808). The board decides gates, claims and capability; its refusal text is shown unchanged. A stale `if_rev`, or a timeout, leads to one `card_get` and never a resend. The drift test now covers `if_rev`.
- **Known limitations:** the Move key is hidden from nobody yet: `board_whoami` read-only mode is not wired (W2). A move sets no `state` line.
