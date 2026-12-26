---
category: Changed
changelog: rusty_ui code blocks draw in the monospace face (card #2001).
---

## 2026-12-26 - rusty_ui code blocks use the monospace face (card #2001)

Refs card #2001. `Block::Code` lines now draw and are cut in `Weight::Mono`
(JetBrains Mono, D6), so code columns align. Inline code spans already did.
