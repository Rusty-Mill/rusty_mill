---
category: Added
changelog: Serve blocks of a plugin's type: `rusty-mux-server --plugin NAME=PATH` and `rusty-mux-ctl create-block --type NAME` and call a plugin's described methods as `TYPE.verb` (C66 slices 1-3).
---
## 2026-12-07 - C66 block plugins in the server

- **Added:** `rusty-mux-server --plugin NAME=ABSOLUTE_PATH` serves blocks of type `NAME` with a plugin built on `rusty_mux_block`; `create-block --type NAME` (also `split-block`, MCP) starts one. The block draws through the normal output path, takes typing and resizes, ends when the plugin does (or is held), and is restored read-only.
- **Changed:** wire: `Features::BLOCK_PLUGINS` (second word) and `Launch.block_type` (field 85). `rusty_mux_server::Config` gains a `plugins` field.
- **Known limitations:** plugin methods are not in the catalog or `block types` yet, no, events, reload or audit lines yet; plugins are not sandboxed; owner-only input is refused for a plugin block.
- **Added:** a plugin block takes at most 64 open calls, and a plugin that draws past the input-rate budget is ended.
- **Added:** the config file's `server.plugins` names plugins (`{"counter": "/abs/path"}`), read at start and on `reload-config`. `rusty_mux_script::Defaults` gains a `plugins` field.
- **Tests:** a `TYPE.verb` call reaches the plugin only for the block's own type (`xy.ping` on an `x` block is refused by the catalog) and never with a byte argument; the plugin-path tests use absolute paths that hold on Windows; the plugin-start-failure test holds its block, so it is not gone before the Attach.
