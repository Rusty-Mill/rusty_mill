---
category: Fixed
changelog: rusty_render_host no longer lets Tab stop on, or Enter activate, a control that is clipped out of sight.
---
## 2027-01-01 - rusty_render_host: clipped controls are out of the tab order

- **Fixed:** the window shell now filters each composed frame through `rusty_ui::reachable`, so `Frame::focus` lists only controls that can be seen (card #2023).
- **Known limitations:** a row scrolled out of a scroll box is also skipped by Tab until it is scrolled into view.
