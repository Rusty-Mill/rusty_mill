---
category: Changed
changelog: "Wheelhouse: the Board and Portfolio glass panels share one flags check, `Chrome::admit`; behaviour unchanged (card #1846)."
---
## 2026-12-25 - Board panel uses Chrome::admit

Card #1846. The Board painter routes its panel material through `Chrome::admit`, the same single check the Portfolio painter uses, instead of its own copy of the flags pipeline. Behaviour is unchanged; the existing fallback, flags and heading tests still pass.
