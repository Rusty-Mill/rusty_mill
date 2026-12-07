---
category: Added
changelog: The Wheelhouse strip shows a chip with how many decisions wait in the "let em loose" inbox.
---
## 2026-12-07 - Inbox count chip

- **Added:** the strip shows "N decisions" (or "1 decision") beside the tab while the inbox has something waiting; it is hidden at zero and clicking it opens the tab (gui-design D106, card #1416). Public API: `gui::Badge` and `ExternalTab::badge()` (default `None`), so any hosted tab can show a chip.
- **Known limitations:** the count refreshes only while the tab is open or has been opened; there is no background polling while it is closed.
