---
category: Added
changelog: Wheelhouse's Mill Board tab can approve a gate (W4): A on a card reads it back, the confirm's Approve button sends one digest-fenced card_approve.
---
## 2026-12-14 - Wheelhouse Approve with readback and digest (card #1812)

- **Added:** `A` in the card detail (refused as "read-only" unless the credential read by `board_whoami` holds `approve` or `admin`) reads the card again and opens a confirm that names the card and shows the readback. Only its Approve button (Cancel has focus; Enter never approves) sends the one `card_approve`, with that read's `text_digest` and `rev` (as `if_rev`, so a card that moved is refused), a `verbatim` of the readback plus `Approve pressed in the Wheelhouse confirm` (it says what happened, not who: the board knows only the credential), and `source` `wheelhouse:board:card-<n>:<digest>`. Offered only where the board's own `gate` flag marks exactly one move out of the card's column and any pending filings agree; `pr_head` comes only from the board's pending filing on the card, never guessed. Both stale-digest answers (refusal and `outcome: expired`) void the confirm and cause one re-read; a refusal is shown as the board said it; a timeout or lost pipe says the outcome is unknown and re-reads once. No bulk approve.
- **Known limitations:** a card with a gate tag but no gate move from its column, or with several, is not offered Approve. Move and Comment are W3 and W2.
