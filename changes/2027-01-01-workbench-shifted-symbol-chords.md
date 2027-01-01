---
category: Fixed
changelog: rusty_workbench chords drop Shift on punctuation symbols (not letters or digits) so ctrl+plus and ctrl+? match (card #2028).
---

## 2027-01-01 - rusty_workbench shifted-symbol chords (card #2028)

- **Fixed:** `Chord::new` clears `shift` on a punctuation symbol (not a letter or digit), so the chord a host builds for Ctrl and a shifted `+` or `?` equals the written `ctrl+plus` or `ctrl+?`. Letters, digits and named keys (`shift+tab`) keep Shift, so `ctrl+1` and `ctrl+shift+1` stay distinct. No existing binding or caller is affected: nothing else in the workspace builds chords. Documented on `Chord`.
- **Known limitations:** A layout where Shift yields a different symbol than US (e.g. `shift+,`) is collapsed to the symbol; a host should pass the logical key. Not tried against winit or a browser; no host uses the crate yet.
