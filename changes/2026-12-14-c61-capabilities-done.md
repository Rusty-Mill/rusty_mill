---
category: Changed
changelog: The mux capability list now shows C61 (client themes, fonts, materials, shaders) as done.
---
## 2026-12-14 - C61 done in CAPABILITIES

- **Changed:** C61 is `done`. Dark and light CPU and GPU screenshots of the
  settings, picker and Window pages and the shader are delivered. Background blur
  was **not** verified live: the Settings control is macOS-only, and the
  `[window] blur` config can also request blur on compatible KDE Wayland. No
  live check ran on either. The owner waived only the live macOS check (D1097);
  the screenshots are not blur evidence and KDE Wayland is unverified. Docs only.
