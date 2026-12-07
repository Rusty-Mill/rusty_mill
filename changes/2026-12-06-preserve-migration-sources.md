---
category: Fixed
changelog: Migration preserves the segment source on destination refusal and verification failure, and refuses overlapping store prefixes before writing output.
---
## 2026-12-06 - Preserve migration sources and reject overlapping prefixes

- **Fixed:** reverse migration checks the destination before opening the source
  and cleanly closes the source on every subsequent error, restoring its active
  hint even when verification fails.
- **Fixed:** both migration directions reject overlapping store prefixes in the
  same directory, including directory aliases, before creating locks or output.
  Missing destination parents are resolved without creating them during the
  guard, then created by the existing lock path. Windows overlap and target
  emptiness checks conservatively recognize case aliases, including Unicode,
  while still reusing a stale lock with different casing. Ordinary
  nonoverlapping companion copies remain byte-for-byte copies.
- **Known limitations:** a failed run still leaves its partial destination for
  operator cleanup. Filesystem errors during source close are reported; the
  unchanged-source guarantee requires that close to succeed.
