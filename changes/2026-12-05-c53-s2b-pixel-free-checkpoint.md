---
category: Added
changelog: A mux client can ask for attach checkpoints without Kitty image pixels, with an optional Hello field and no feature bit.
---
## 2026-12-05 - C53 S2b, part 1: pixel-free checkpoint (card #1559, rusty_term D463)

- **Added:** an optional `Hello` field (tag 80), echoed in `Welcome` when granted, asks for checkpoints that carry each stored image's shape (id, size, frame count) and its placements but no pixels. The server grants it only with `IMAGES`; an older server ignores the field and the Welcome says it was not granted. `rusty_term_core::checkpoint::encode_lazy` and `encode_split_lazy` write it; the decoder reads the shapes as `Grid::image_stubs()`, bounded (16 images, 16 Mi pixels each, no repeated ids, none that is also stored), and `Grid::fill_image` takes the fetched pixels and draws the placement. Plain and `IMAGES` checkpoints are byte-for-byte unchanged.
- **Known limitations:** No shipped client asks for it yet, so nothing changes for a user. Live output still carries image pixels to every client (stripped in part 2), and the GUI fetch through `terminal.blob-read` and the 256 MiB server-wide cap come in part 3. A fetch yields an image's current frame, so a stub with several frames draws one.
