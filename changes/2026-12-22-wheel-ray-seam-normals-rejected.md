---
category: Changed
changelog: Record that smoothing wheel-ray contact normals at facet seams fails the gated goldens (rocket_league O012).
---
## 2026-12-22 - Wheel-ray seam normal smoothing tried and rejected

- **Changed:** O012 records the experiment (card #1327): blending the wheel-ray normal toward the neighbouring facet worsens `probe_wall_ride_45` at a 5 uu band and still exceeds its max bound at 1 uu. No code change.
- **Known limitations:** `wallg_*` / `wallgm_*` were not scored; their recordings are not on BEAST.
