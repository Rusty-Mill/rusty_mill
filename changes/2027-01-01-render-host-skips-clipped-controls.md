---
category: Fixed
changelog: rusty_render_host no longer lets Tab stop on, or Enter activate, a control that is clipped out of sight.
---
## 2027-01-01 - rusty_render_host: clipped controls are out of the tab order

- **Fixed:** the window shell now filters each composed frame through `rusty_ui::reachable`, so `Frame::focus` lists only controls that can be seen (card #2023).
- **Added:** `App::reveals_focus` (default false). A scrolling menu or dialog returns true to keep its clipped controls in the tab order and scroll them into view itself (`rusty_ui::settle`), so a tall dialog stays traversable.
- **Fixed:** Enter or Space now presses only a target the current frame shows, so a key that lands before the redraw that reveals a scrolled-off control cannot activate it.
- **Known limitations:** with the default, a row scrolled out of a scroll box is skipped by Tab until it is scrolled into view.
