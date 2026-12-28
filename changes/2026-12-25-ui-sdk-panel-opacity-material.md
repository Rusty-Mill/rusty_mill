---
category: Added
changelog: "rusty_render: Chrome::panel gives an opted-in content panel a glass material at a chosen opacity, clamped to a tested floor (card #1846)."
---
## 2026-12-25 - Render: opt-in panel opacity material

- **Added:** `Chrome::panel(flags, opacity, blurred) -> Option<Material>`, with `PANEL_FLOOR` (0.75, blurred GPU path) and `PANEL_FLOOR_CPU` (0.9, no blur). It returns `None` (plain opaque panel) at opacity 1.0 or more, for NaN, and when reduced transparency or high contrast is on. Below the floor the value is clamped up, so the contrast guarantee holds for every value the setting can take (D1142, D1232).
- **Why:** card #1846 slice 1. Text holds 4.5:1 against the worst backdrop (black or white) down to 0.74 opacity in dark and 0.54 in light, so 0.75 is the tested floor. The CPU path has no blur, so its floor is higher.
- **Tests:** a sweep over every 1% opacity in dark and light on both paths; clamping, NaN and the two opaque flags.
- **Known limitations:** nothing calls it yet. The Wheelhouse setting (a global default, overridable per panel type) and the quality-step order follow in later slices of the same card.
