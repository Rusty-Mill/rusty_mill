---
category: Fixed
changelog: rusty_ui::wrap drops leading spaces that would keep the first word from fitting (card #1867).
---

## 2026-12-24 - rusty_ui wrap: leading spaces give way

Refs card #1867. Leading spaces on the first line are dropped when they would
keep its first word or character from fitting, so `"    a"` at width 1 wraps to `["a"]`.
