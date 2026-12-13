---
category: Fixed
changelog: rusty_term gui: app tabs that do not fit the top strip stay reachable through a "{n} more" list, and the clients line yields to them first.
---
## 2026-12-13 - App tabs stay reachable in a narrow window

- **Fixed:** at the default window size Wheelhouse showed only "let em loose"; the other app
  tabs were dropped and could not be opened. The "clients attached" line now yields first, and
  tabs that still do not fit are listed under a "{n} more" chip. The open tab always stays in
  the strip (D1087, D1088).
- **Known limitations:** below about 700 px the chip itself may not fit beside a long session
  name. Resizing the window closes the open list.
