---
category: Added
changelog: In the Portfolio tab, Up and Down select a finding and Enter shows everything Portfolio Intelligence said about it.
---
## 2026-12-11 - Wheelhouse: Portfolio tab detail

- **Added:** Up and Down move a selection through the findings (the selected row has a raised bar); Enter opens a detail view (repositories and evidence one row each, by name where the registry listed it, last observed work and window for dormancy, and PI's hedges) and Enter again goes back (card #1707, slice 4b, Nano's choice of selection plus a key to open, using `TabKey::Enter` from #2325). Read-only: no key acts on Portfolio Intelligence.
- **Known limitations:** no dormancy chip on the tab yet (needs a per-tab chip). Not checked visually. The selection and detail are dropped when the tab closes or a new read lands.
