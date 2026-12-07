# Board UI conventions

Overlays (the card dialog, milestone dialog, settings) follow these defaults. New overlays do too.

- **Click outside closes.** A click on the backdrop closes the dialog (`closeOnBackdrop` in `ui.html`).
  Only a press that also began on the backdrop counts, so a text-selection drag that ends outside does not.
- **Unsaved work wins.** If the dialog holds unsaved edits or a half-typed comment, a backdrop click keeps
  it open and says why; Save or Dismiss decides. Escape and Dismiss still close it.
- **A close control is always visible.** The card dialog's header is sticky, with a ✕ at its right edge,
  so it is on screen without scrolling at any width.
- **Focus returns** to the card that was open. Cards take focus with `tabIndex=-1`, so they are not Tab stops
  that Enter does nothing on.
- **Toasts show above dialogs.** A toast is placed in the open modal dialog (outside it the page is inert and
  under the backdrop) and drawn as a manual popover in the top layer.
- The sign-in box is exempt: nothing works without a token.

Checked by `tests/ui/overlay_close.mjs`. Owner decision (Nano, 2026-12-07, card #1721): the same default
applies across his apps; the remind-me dashboard and Wheelhouse get their own cards.
