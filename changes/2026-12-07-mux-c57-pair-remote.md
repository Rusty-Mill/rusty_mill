---
category: Added
changelog: "The pair overlay can make a pairing token on a server on another host over ssh (C57 slice 5)."
---
## 2026-12-07 - C57 pairing, slice 5: remote minting over ssh

- **Added:** with `RUSTY_MUX_PAIR_SSH=HOST`, `Settings::mint` runs `ssh -T -o BatchMode=yes HOST CTL pair ... --yes` instead of a local ctl; `RUSTY_MUX_PAIR_FILE` is then the server's absolute path on HOST, `RUSTY_MUX_REMOTE_CTL` names the remote ctl (as shell text) and `RUSTY_MUX_SSH` the `ssh` program. Every word is quoted for the remote shell and the host is checked as `--ssh` does. The login never asks: a key or agent is needed. Pack D515 (Nano's choice, 2026-12-07).
- **Changed:** `check_host` and the shell quoting moved from `rusty_mux_client::ssh::bridge` to `rusty_mux_script::pair`; behaviour unchanged.
- **Known limitations:** No new wire message, no new dependency. Not checked against a real ssh login or a live tailnet (#276 is still open). Security review wanted: it runs a command on another host.
