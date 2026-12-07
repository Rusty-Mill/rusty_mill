---
category: Added
changelog: The Wheelhouse GUI asks for lazy images and, where the server grants them, fetches the pixels of each image it shows on demand.
---
## 2026-12-07 - C53 S2b/S3 part 3b: GUI fetches lazy images

- **Added:** the GUI sends `Hello.lazy_images`, shows shape-only images as placeholders, and fetches pixels with `terminal.blob-read` only for images with a placement in a pane's viewport (D463); one scrolled into view is fetched then. Animated images fetch only the current frame. A failed fetch draws nothing.
- **Unchanged:** the mux server's `lazy-images` feature stays off by default until the server-wide image cap (PR #2190) is on main, so a shipped server still answers with the full checkpoint.
