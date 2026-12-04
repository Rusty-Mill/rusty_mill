---
category: Added
changelog: The mux server sends Kitty image placements in the attach checkpoint to clients that ask (Features::IMAGES, bit 61).
---
## 2026-11-30 - Image placements in the attach checkpoint (C53 S2, card #1559)

- **Added:** `Features::IMAGES` (bit 61). A client that asks gets the checkpoint's trailing placements section, so a reattach knows where each stored Kitty image sits. `rusty_mux_client`'s pane set asks for it. Test `server/tests/images.rs`.
- **Known limitations:** Pixels still ride the checkpoint as before; descriptor-only attach with `blob_read` (S2b, S4) and drawing in the GUI (S3) come later.
