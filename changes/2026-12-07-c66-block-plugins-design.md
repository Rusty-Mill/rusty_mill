---
category: Added
changelog: Add the rusty_mux_block SDK for block plugins (frames, serve loop, host, sample) and design C66.
---
## 2026-12-07 - C66 block plugins: SDK and design

- **Added:** `rusty_mux_block` (new crate, name accepted by Nano): the control-channel frames, a blocking `Plugin` and `serve`/`run`, a `Host` that runs a plugin process with deadlines and kills, and the `rusty-mux-block-counter` sample plugin. `docs/projects/mux/C66-BLOCK-PLUGINS.md` is the design; pack D600 to D607.
- **Known limitations:** not wired into `rusty-mux-server` yet (no `Launch` field, `Features` bit or `block types`); plugins are unsandboxed by design in v1; one `Cargo.lock` entry for the new crate and no new third-party dependency.
