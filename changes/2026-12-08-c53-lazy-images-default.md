---
category: Changed
changelog: The mux server now grants lazy images by default, so the GUI fetches Kitty pixels on demand instead of receiving them in every checkpoint.
---
## 2026-12-08 - C53: lazy-images on by default

- **Changed:** `rusty_mux_server` feature `lazy-images` is a default feature (Nano, 2026-12-07), now that the server-wide image cap (#2190) and the GUI fetch (#2206) are on main. `--no-default-features` restores the full checkpoint.
