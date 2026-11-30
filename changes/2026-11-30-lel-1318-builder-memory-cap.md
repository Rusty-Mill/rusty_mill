---
category: Fixed
changelog: rusty_orch builders cap memory with their cgroup's memory.max instead of a 16 GiB RLIMIT_AS, which broke the Claude CLI's WebAssembly (D274).
---
## 2026-11-30 - Builders: memory cap in the cgroup, not RLIMIT_AS (#1318, D274)

- **Fixed:** the #1318 free pass answered the handshake, but V8 then aborted with "WebAssembly.instantiate(): Out of memory". The jail's only memory cap was a 16 GiB RLIMIT_AS, and V8 reserves about 10 GiB of address space per wasm memory. `rusty_orch builder run` now enables the memory controller below `--cgroup-parent` and writes the builder cgroup's `memory.max` = 16 GiB before the holder and the launch. It fails the session before the agent starts if it can't. The jail's RLIMIT_AS becomes a 1 TiB backstop. `jail.json`, `lel-jail` and `rusty_sandbox` don't change.
- **Fixed:** `1318-acp-handshake.py` caps its jail the same way and passes only if the agent is still up, with no abort on stderr, 5 s after `session/new`. `1318-toy-run.sh` moves the mux into a leaf so the run's cgroup can hand the memory controller down, and it stops with the fix printed if the user manager doesn't delegate memory.
- **CI:** the acceptance job enables `+memory` in its `lel-ci` cgroup.
