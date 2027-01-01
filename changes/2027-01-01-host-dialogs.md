---
category: Added
changelog: The native UI host gives apps file and message dialogs through Cx, backed by the OS with the new dialogs feature.
---
## 2027-01-01 - Native dialogs on the host

- **Added:** `rusty_render_host::dialogs`: a `Dialogs` trait (`open_file`, `save_file`, `confirm`), a `Declined` adapter that always cancels (the default) and, with the new `dialogs` feature, a `System` adapter over rfd 0.17 (`default-features = false`, portal backend on Linux; owner OK on the dependency 2027-01-01, card #1863). Apps reach it as `Cx::dialogs`.
- **Changed:** `Cx` gains a `dialogs` field; one test in `rusty_wiki` builds one and is updated.
- **Known limitations:** calls block the event loop while open. The OS adapter is not driven by hand here (no display). Multi-window and the final expert review remain.
