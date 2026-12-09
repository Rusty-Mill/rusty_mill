---
category: Added
changelog: A block plugin's events reach clients as `plugin-event` (C66 slice 7).
---
## 2026-12-08 - C66 plugin events

- **Added:** the events a block plugin described reach clients that negotiate the new `PLUGIN_EVENTS` feature bit as `Event::PluginEvent` (event kind 39), shown by `rusty-mux-ctl events` as `plugin-event` and nameable in rules. Only described events pass; values are cut to 1024 characters and cleaned of control characters.
- **Changed:** public API: `rusty_mux_core::Event::PluginEvent`, `Mux::note_plugin_event`, and the `plugin-event` entry of `rusty_mux_script::EVENTS`.
