---
category: Added
changelog: rusty_ui windowed list builder, which builds only the visible rows of a long list (card #1865).
---

## 2026-12-26 - rusty_ui windowed list (card #1865)

Refs card #1865. `windowed`, `visible` and `max_offset`: a scroll box that builds
only the rows it shows, with spacers for the rest, so the box scrolls over the
whole list. For the Nexus file tree and the search results list. The caller keeps
the offset (wheel turns arrive as `Act::Scroll`). Popover, tooltip, splitter,
select and form rows follow.
