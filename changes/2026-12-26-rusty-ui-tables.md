---
category: Added
changelog: rusty_ui rich text blocks draw tables (card #1867).
---

## 2026-12-26 - rusty_ui table block (card #1867)

Refs card #1867. `Block::Table { header, rows }`: Medium header cells over a
rule, rows below, equal-width columns, cells wrap inside their column; a short
row leaves cells empty and extra cells are dropped.
