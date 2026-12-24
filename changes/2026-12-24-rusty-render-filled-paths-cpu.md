---
category: Added
changelog: rusty_render CPU filled paths and curve flattening scaled by the largest stretch (card #1866, CPU only).
---
## 2026-12-24 - rusty_render CPU filled paths and scale-aware flattening (card #1866)

- **Added:** `Pixmap::fill_path` fills closed polylines by the non-zero rule, edge pixels covered by exact area over 16 sub-scanlines (`vector::close`, `vector::fill_coverage`), and `paint::flatten_at` / `vector::path_lines` give a curve and an arc more segments the more the transform stretches them (largest singular value, capped at 96), so a zoomed curve stays smooth. Output at scale 1 is unchanged.
- **Known limitations:** CPU only. There is no scene `Item` for a fill yet and the wgpu backend does not draw one; that needs a Beast GPU capture and stays open on the card, as do the wasm size delta, the golden and the gallery check.
