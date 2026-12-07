---
category: Added
changelog: Mux server keeps all blocks' Kitty images within 256 MiB, dropping the oldest block's oldest images first and telling pixel-free clients.
---
## 2026-12-07 - C53: server-wide image budget

- **Added:** the mux server caps the Kitty images of all blocks together at 256 MiB (4 bytes a pixel, every animation frame counted). Over the cap, the lowest-numbered block with images loses its oldest image first. Pixel-free clients of that block are sent a delete for each; `Grid::image_bytes` and `Grid::drop_oldest_image` are new public methods. (D395, rusty_term D660)
- **Known limitations:** "oldest block" is the lowest block id, not the least recently used. Full-pixel clients are not told of a drop until they re-attach.
