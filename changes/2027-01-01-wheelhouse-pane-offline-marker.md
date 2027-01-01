---
category: Fixed
changelog: A wheelhouse pane whose own connection dropped now says "Reconnecting…" in its header while input is refused, instead of dropping typing silently.
---
## 2027-01-01 - wheelhouse: a pane says it is reconnecting while its connection is down

- **Fixed:** while a pane's own mux connection is down, typing is refused (changes/2027-01-01-wheelhouse-pane-reconnect.md) and the block header now says "Reconnecting…" in the neutral ink, with no button, until the new connection is installed. Open and owner-only blocks alike (card #2008, D1299). New additive `Feed::Offline(bool)` step.
- **Known limitations:** no "Disconnected" state: a pane that ends closes, as before. A still-connecting pane's look is a separate open question (Q1071). A pane's marker is bound to its pane instance: a late note from an earlier pane of the same key is ignored, and a new pane starts connected.
