---
category: Fixed
changelog: rusty_term gui: app tabs that do not fit the top strip stay reachable through a "{n} more" list, and the clients line yields to them first.
---
## 2026-12-13 - App tabs stay reachable in a narrow window

- **Fixed:** at the default window size Wheelhouse showed only "let em loose"; the other app
  tabs were dropped and could not be opened. The "clients attached" line now yields first, and
  tabs that still do not fit are listed under a "{n} more" chip. The open tab always stays in
  the strip (D1087, D1088).
- **Fixed:** at narrow widths a terminal tab stays beside the app tabs, as its number alone if
  need be, so there is always a way back from an app page; the open tab is never left out of
  both the strip and the list.
- **Known limitations:** in a very narrow window the open tab's label is cut to "…", and a long
  session name can leave no room for the tabs at all. Resizing closes the open list.
