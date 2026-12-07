---
category: Added
changelog: Serve blocks of a plugin's type: `rusty-mux-server --plugin NAME=PATH` and `rusty-mux-ctl create-block --type NAME` (C66 slice 1).
---
## 2026-12-07 - C66 block plugins in the server

- **Added:** `rusty-mux-server --plugin NAME=ABSOLUTE_PATH` serves blocks of type `NAME` with a plugin built on `rusty_mux_block`; `create-block --type NAME` (also `split-block`, MCP) starts one. The block draws through the normal output path, takes typing and resizes, ends when the plugin does (or is held), and is restored read-only.
- **Changed:** wire: `Features::BLOCK_PLUGINS` (second word) and `Launch.block_type` (field 85). `rusty_mux_server::Config` gains a `plugins` field.
- **Known limitations:** no plugin methods (`TYPE.verb`), `block types`, events, reload or audit lines yet; plugins are not sandboxed; owner-only input is refused for a plugin block.
