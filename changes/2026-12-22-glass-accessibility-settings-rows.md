---
category: Added
changelog: The terminal Settings page gains Reduce transparency and Increased contrast rows (system, on, off) for glass chrome (card #1843).
---
## 2026-12-22 - Settings rows for the glass accessibility overrides

- **Added:** two rows after "Reduce motion" on the Appearance page, "Reduce transparency" and "Increased contrast", each cycling system, on, off. They write `[window] reduce_transparency` and `[window] high_contrast`; "system" removes the key. Applying a change updates the live config, which `glass_flags::flags` reads at paint time.
- **Windows:** still no OS probe (D1164, the owner's call): use the rows or the keys there.
- **Tests:** both rows cycle system, on, off and system removes the key; the field and scroll counts follow the two new rows.
