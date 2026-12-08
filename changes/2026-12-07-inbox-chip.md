---
category: Added
changelog: Every Wheelhouse window's strip shows a chip with how many decisions wait in the "let em loose" inbox, from startup.
---
## 2026-12-07 - Inbox count chip

- **Added:** the strip shows an inbox icon and "N decisions waiting" ("1 decision waiting") while the inbox has something waiting; it is hidden at zero (gui-design D53, D106, card #1416). Every window reads the inbox when it opens, through the same board client as the tab, so the chip shows without the tab ever being opened; the count is shared, so a read in one window shows in all (D129).
- **Interim (gui-design D129):** clicking the chip selects the "let em loose" tab, and the chip has no chevron. The D53 "Decisions waiting" popover (mockup L2a) and its chevron come in a later slice.
- **Changed:** where the strip is tight, the chip shrinks to its count and then drops before the "let em loose" tab and "+" lose their room.
- Public API: `gui::Badge` (count and label), `ExternalTab::badge()` (default `None`) and `ExternalTab::start()` (default does nothing), so any hosted tab can show a chip; `wheelhouse::lel::Waiting` is the shared count `LelHost::new` takes.
- **Known limitations:** the count is read when a window opens and whenever the tab reads the inbox; there is no periodic polling, so it can go stale while every window stays open. Another window picks up a newer count at its next repaint.
