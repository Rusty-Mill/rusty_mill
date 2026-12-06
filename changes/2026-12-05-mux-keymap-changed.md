---
category: Added
changelog: The rusty_mux server announces a `keymap-changed` event when a config reload changes the key bindings (C43, slice 3).
---
## 2026-12-05 - `keymap-changed` event (C43, slice 3)

- **Added:** event kind 38 `KeymapChanged {hash, count}`, negotiated with `Features::KEYMAP`, bit 0 of a second `Features` word (rusty_term D511). `rusty-mux-ctl events` prints it and rules can name it. `rusty_mux_script::binds_hash` fingerprints a keymap.
- **Changed:** Hello and Welcome carry an optional second features word (field 81), left off while empty, so older peers are unaffected. `Features::bits()` and `from_bits()` still mean the first word.
- **Known limitations:** wire is Proposed until Nano's review (D27). Binds that do not parse announce nothing; a client's own overrides are not part of the hash. The event does not carry the keymap, clients read it from their copy of the config.
