---
category: Added
changelog: In the GUI workspace explorer, `[` and `]` move to the previous or next block of the same card.
---
## 2026-12-04 - rusty_term GUI: card-wide workspace explorer (#1573, gui-design D109, D379, D380)

- **Added:** while the explorer panel has the keyboard, `]` and `[` move its tree to the next or previous block of the same card that is shown in the window (layout, then floating blocks; wraps at both ends). The block takes the focus, so its accent border shows which block the tree is, and its input lease is taken the usual way. The header shows "{i} of {n}" and the footer adds `[` `]` "Block" only when the card has two or more shown blocks; otherwise the keys do nothing. Closing the panel gives the focus back to the block it opened on, unless the user focused another block since.
- **Changed:** a tree on a block other than the one it opened on is read for listing only (rusty_term D380 (3), as the TUI does): no change marks, attribution note or size and age. The adapter takes this as a new `Explored::Peek`. A peer whose lease another client holds reads "Leased elsewhere, {holder} has input" and offers no take-over (D109, D380 (1)); with the holder unknown it keeps "Take over first". The footer's size and age text now gives way to the key hints instead of overlapping them.
- **Known limitations:** blocks of the card in other windows or detached are not reached. Unlike the TUI, the GUI holds only the focused block's lease (pack D102), so the origin's lease is given back while the tree is on another block. The card is the launcher's unverified label. No new wire.
