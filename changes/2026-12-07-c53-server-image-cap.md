---
category: Added
changelog: Mux server keeps all blocks' Kitty images within 256 MiB, dropping the oldest block's oldest images first and telling pixel-free clients.
---
## 2026-12-07 - C53: server-wide image budget

- **Added:** the mux server caps the Kitty images of all blocks together at 256 MiB (4 bytes a pixel, every animation frame counted). Over the cap, the oldest block with images (the one the server took on first) loses its oldest image first. Pixel-free clients of that block are sent a delete for each, at the first point its output is between sequences and before any byte after it; `Grid::image_bytes`, `Grid::drop_oldest_image` and `AnsiParser::is_idle` are new public methods. (D395, D463)
- **Known limitations:** a block's age counts from when this server run took it on, so blocks restored after a restart count from their restore. Full-pixel clients are not told of a drop until they re-attach. A delete owed to a block whose output stopped inside a sequence waits for its next output.
