---
category: Added
changelog: rusty_ui form row and form section builders (card #1865).
---

## 2026-12-26 - rusty_ui form rows (card #1865)

Refs card #1865. `form_row` (label, optional hint, a control on the right, the
control and label centred on a 36 or 52 px line) and `form_section` (a title,
then rows with a hairline between each pair). For the settings page and the
plugin configuration dialog. Popover, overlay layer with focus trap, tooltip,
splitter and select follow.

Both builders take the font and an exact width, and `form_row` a control slot width: label, hint and title are cut with "…" to the room left, so nothing leaves the row.
A row narrower than its control slot plus pads is an empty line of that width (no control, so no hit outside it); `form_section` takes `FormItem`s and builds every row at its own width.
