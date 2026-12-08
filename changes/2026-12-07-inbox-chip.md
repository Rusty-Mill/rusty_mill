---
category: Added
changelog: Every Wheelhouse window's strip shows a chip with how many decisions wait in the "let em loose" inbox, from startup, refreshed every minute.
---
## 2026-12-07 - Inbox count chip

- **Added:** the strip shows an inbox icon and "N decisions waiting" ("1 decision waiting") while the inbox has something waiting; it is hidden at zero (gui-design D53, D106, card #1416). Every window reads the inbox when it opens, through the same board client as the tab, so the chip shows without the tab ever being opened; the count is shared, so a read in one window shows in all (D129).
- **Interim (gui-design D129):** clicking the chip selects the "let em loose" tab, and the chip has no chevron. The D53 "Decisions waiting" popover (mockup L2a) and its chevron come in a later slice.
- **Changed:** where the strip is tight, the chip shrinks to its count and then drops before the "let em loose" tab and "+" lose their room.
- Public API: `gui::Badge` (count and label), `ExternalTab::badge()` (default `None`) and `ExternalTab::start()` (default does nothing), `ExternalTab::tick()` (default: no timer; a hosted tab runs timed work and names its next wakeup), so any hosted tab can show a chip; `wheelhouse::lel::Waiting` is the shared count `LelHost::new` takes.
- **Refresh (rusty_term D661):** while `[lel] board_url` is set, the chip reads the inbox again every 60 s, with one read in flight per GUI process; every window shares the count and repaints when it changes. A window whose tab is showing skips the timer read, since the tab reads for itself. After a failed read the chip keeps its last count and the delay doubles up to 10 min; a good read sets it back to 60 s. The wait rides the GUI loop's existing timer wakeup, and the read goes through the same board client as the tab.
