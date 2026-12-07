---
category: Changed
changelog: rusty_mux_client now owns the bounded socket dial and the saved-host resolver, so the GUI's host hub (C58) can share them with rusty-mux-ctl; no behaviour change.
---
## 2026-12-04 - Share the host resolver between ctl and the GUI (C58, slice 2)

- **Changed:** `Stop`, the bounded socket dial, the plain "no server" wording, and the `--host` resolver (hosts file, config-declared hosts and overlay, local socket, OpenSSH forward, pinned TLS relay, token file) move from `rusty-mux-ctl` into `rusty_mux_client` (`stop`, `dial`, `reach`). ctl re-exports `Stop` and maps the resolver's refusal kinds to its exit codes. No behaviour change; the moved tests moved with the code.
- **Changed:** `rusty_mux_client` gains the workspace dependency `rusty_libc` on Linux (the non-blocking connect that bounds a dial), approved by Nano on the C58 thread.
- **Known limitations:** the GUI does not use it yet; the hub UI is the next slice.
