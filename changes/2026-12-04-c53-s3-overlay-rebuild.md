---
category: Added
changelog: The GUI now draws Kitty images that were placed before it attached, not only half-block cells.
---
## 2026-12-04 - C53 S3 overlay rebuild (card #1560)

- **Added:** `checkpoint::decode` rebuilds the pixel overlays (`GridImage`) from a checkpoint's placements and Kitty store when the `gui` feature is on, so a client that attaches after an image was drawn shows the image through the existing gpu and cpu paths. Animated stored images play through `anim`. No wire, feature-bit or server change, and no `terminal.blob-read` call: the pixels already ride the checkpoint (rusty_term D397, D452). The fetch step comes with S2b.
- **Known limitations:** Images drawn after attach already worked; this closes only the pre-attach gap. The look rules (clip, veils, nothing for an unshowable image) are not yet recorded in the gui-design pack.
