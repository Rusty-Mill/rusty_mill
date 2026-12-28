---
category: Changed
changelog: Regenerate the Millwright, rusty_term, rusty_fuse and Wheelhouse pack files from the remind-me log (#1712).
---
## 2026-12-27 - Regenerate pack files after the #1712 hand-offs

- **Changed:** the generated `DECISIONS.md` / `OPEN_QUESTIONS.md` exports for Millwright, rusty_term, rusty_fuse and Wheelhouse now match the remind-me log. The new rows include D1286, Q1055 answered by D1288, and the rusty_fuse Q12 ref, which has been restored. Each file is an exact export, sealed, with no hand edits.
- **Known limitations:** Wheelhouse shows one unnumbered row, a merge note that was stored as a decision. Fixing it takes a retype in the store.
