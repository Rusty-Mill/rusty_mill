---
category: Added
changelog: Settings opens a theme picker, a list beside a live preview, from the Color theme row (Mill Board #1540).
---
## 2026-12-10 - Settings: theme picker with preview (Mill Board #1540)

- **Added:** pressing Enter on `Color theme` opens a list of the themes (each tagged Built-in or User, `auto` last) beside a sample terminal in the highlighted theme's own colours with its 16 swatches (gui-design D122). Up and Down, or a click, preview the theme live; Enter keeps it; Esc goes back to the theme the page opened with. A user theme file that does not load is not offered, and a notice under the list names the file and the reason.
- **Known limitations:** first-run setup keeps its one-key cycling; a broken file shows only as the notice, not as a greyed list entry; a custom theme that matches no named theme still shows as `default`, as before.
