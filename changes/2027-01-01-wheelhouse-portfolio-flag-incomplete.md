---
category: Fixed
changelog: Wheelhouse Portfolio tab shows findings lacking evidence or PI's advisory mark, flagged in text, instead of hiding them.
---
## 2027-01-01 - Portfolio tab flags incomplete findings instead of hiding them

- **Fixed (wheelhouse):** the Portfolio view model no longer filters findings that lack evidence or Portfolio Intelligence's hedge, and the "n hidden: incomplete" notice is gone (D1061). Such a finding is listed with a `NOT AN EVIDENCED INSIGHT (reason)` text prefix on its list row and on the first row of its opened detail (ahead of any long evidence list, kept on the dimmed last-good view), so the flag does not rest on colour. `Snapshot.hidden` is removed.
- **Known limitations:** display only; the flag wording is fixed and untranslated.
