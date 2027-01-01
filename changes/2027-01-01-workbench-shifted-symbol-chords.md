---
category: Fixed
changelog: rusty_workbench chords drop Shift on symbols and digits so ctrl+plus and ctrl+? match (card #2028).
---

## 2027-01-01 - rusty_workbench shifted-symbol chords (card #2028)

- **Fixed:** `Chord::new` clears `shift` on a character with no case, so the chord a host builds for Ctrl and a shifted `+` or `?` equals the written `ctrl+plus` or `ctrl+?`. Letters and named keys (`shift+tab`) keep Shift. Documented on `Chord`.
- **Known limitations:** `shift+1` and `1` are now one chord. Not tried against winit or a browser; no host uses the crate yet.
