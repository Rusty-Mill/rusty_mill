---
category: Added
changelog: List the block types plugins serve with `block-types` (C66 slice 5).
---
## 2026-12-08 - C66 block-types

- **Added:** the `block-types` request (client type 0x3b) lists each configured plugin's type, methods and events as the plugin describes them. It needs `Features::BLOCK_PLUGINS`; no new bit.
- **Changed:** wire: `Message::BlockTypes` in `rusty_mux_proto` (public API). It starts each plugin once per call.
