---
category: Added
changelog: The Wheelhouse GUI attaches with lazy images and fetches each image's pixels on demand; the mux server grants lazy images by default.
---
## 2026-12-07 - C53 S2b/S3 part 3b: GUI fetches lazy images

- **Added:** the GUI sends `Hello.lazy_images`, shows shape-only images as placeholders, and fetches pixels with `terminal.blob_read`. Animated images fetch only the current frame.
- **Changed:** server feature `lazy-images` is on by default (Nano, 2026-12-07); `--no-default-features` gives the old full checkpoint.
