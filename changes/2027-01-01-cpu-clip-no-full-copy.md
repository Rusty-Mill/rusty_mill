---
category: Fixed
changelog: The CPU painter clips at the source instead of copying and rescanning the whole framebuffer for every clip.
---
## 2027-01-01 - CPU painter clips without a full-screen copy

- **Fixed:** `Scene::paint` saved the whole pixmap and rescanned it per `Clip` (about 32 MiB at 4K however small the area). The pixmap now carries a clip box that its fill, border, stroke, text and image paths honour. 400 small clips on a 3840x2160 pixmap, release build: 7.39 s before, 11.4 ms after per repaint. Output is unchanged; the existing clip tests pass.
- **Known limitations:** Clip edges still follow `Rect::pixel_box`, as before.
