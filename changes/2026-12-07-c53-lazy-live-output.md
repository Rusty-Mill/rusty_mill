---
category: Added
changelog: Mux server cuts Kitty pixels from live output for clients that ask for lazy images, and tells them each image's shape instead (off in shipped builds).
---
## 2026-12-07 - C53 S2b part 2: pixel-free live output

- **Added:** `rusty_term_core::kitty_lazy` (output splitter, `LazyOutput`, private `a=s` shape declaration). A client that sent `lazy_images` gets live Kitty commands with their payload cut, then a shape declaration, a delete for each image the server evicted, and a placement for transmit-and-display. A placement against a shape-only image moves the cursor as on the server. No wire change.
- **Fixed:** stub pixel budgets now count animation frames.
- **Known limitations:** still gated behind the server's `lazy-images` feature (off in shipped builds) until the GUI fetch and the server-wide cap land (part 3). Live placements on a lazy client draw no half-block cells; the picture covers them.
