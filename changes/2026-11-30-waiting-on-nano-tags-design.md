---
category: Added
changelog: Mill Board board_list takes a tag filter, and cards lose needs-nano and needs-hands-on when they close; design note for card #1656.
---
## 2026-11-30 - Waiting-on-Nano tags (Mill Board #1656)

- **Added:** `board_list` takes `tag` (exact match), so a voice pass can list `needs-nano` decisions, then `needs-hands-on` tasks. Design note `crates/apps/rusty_mill_board/docs/waiting-on-nano-design.md`.
- **Changed:** a card that closes (move to Done, merge close, or close with a reason) loses `needs-nano` and `needs-hands-on`, and tag edits on a Done card cannot restore them. An untagged `board_list` query keeps its pre-upgrade cursor text.
- **Known limitations:** The migration of existing cards is a separate, later step; an unclosed card does not get its tags back.
