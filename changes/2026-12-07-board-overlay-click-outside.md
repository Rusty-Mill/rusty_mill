---
category: Changed
changelog: Mill Board dialogs close on a click outside them and the card dialog has an always-visible close control.
---
## 2026-12-07 - Mill Board: click outside closes a dialog (#1721)

- **Changed:** the card, milestone and settings dialogs close on a backdrop click; the card header is sticky with a ✕ control, and focus returns to the card (cards take focus without becoming Tab stops). Unsaved edits keep the card open.
- **Fixed:** toasts show above an open dialog (the unsaved-edits notice, and any toast over the card dialog or settings) instead of behind its backdrop, and stay announced.
- **Known limitations:** the remind-me dashboard and Wheelhouse are not changed.
