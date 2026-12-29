---
category: Changed
changelog: Portfolio and Let Em Loose glass bars use a thinner fill so their accent wash shows.
---

## 2026-12-26 - Portfolio and LEL glass bars show their wash

Same complaint as the strip and block headers (Nano, 2026-12-26: glass "has never looked
like anything"). The Portfolio title bar and the Let Em Loose bars sat under the 0.85 fill
of `Chrome::glass`, which hides 85% of the wash behind them. They now use
`glass::bar_material`: the same material with a 0.7 fill, and still opaque under reduced
transparency or high contrast. Text on these bars was already `text` ink.

- **Known limitations:** not yet captured by eye on Beast; it is still a tint over a wash,
  not blur of a real backdrop.
