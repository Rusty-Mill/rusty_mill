---
category: Added
changelog: The rusty_term settings page draws its title row, category rail and footer as chrome glass, opaque under reduced transparency or high contrast.
---
## 2026-12-24 - Glass chrome on the settings page

- **Added:** the settings page's title row, category rail and footer hint bar sit on chrome glass over the soft accent wash, as the tab strip does (D1132, card #1949, rusty_term D1264). The page stays a pixmap painter, so the wash is tinted but not blurred (nothing is behind it to blur). Cards, rows, values, widgets, the search field, the theme picker and the font list stay opaque. Ink on glass is `text` or `accent` only: inactive rail labels, footer hint verbs and the save state use `text` instead of `muted`. Reduced transparency or increased contrast keep the page fully opaque.
- **Changed:** the strip's glass material and wash are shared (`strip::glass_material`, `wash_region`); `settings_view::paint` takes the glass flags.
- **Known limitations:** no Beast (GPU) capture yet. The rail is glass too (D1247); it can go back to flat if that reads wrong in the capture.
