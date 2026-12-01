---
category: Security
changelog: jail.json gains an optional `net` (gateway, listen). With it, lel-jail gives the agent a network namespace whose only way out is a forwarder to the one gateway address (#1412 S2).
---
## 2026-11-30 - lel-jail: gateway-only egress (#1412 S2)

- **Security:** `jail.json` takes an optional `net`: `{"gateway": "<ip:port>", "listen": <port>}`. The gateway must be a literal address, so there is no name to resolve. Ports of 0 and unknown fields are refused, and no value can ask for the internet. With `net`, the jail's init enters a new network namespace, brings up its loopback, and listens on `127.0.0.1:<listen>`. It hands that listener to a forwarder that `lel-jail` forked before entering any namespace, and closes its own copy. It starts the agent only after the forwarder answers that it holds the listener; if the forwarder closes, gives a wrong answer or is silent for 10 seconds, the launch fails (exit 125). The answer confirms the handoff only, not that the gateway answers or that the forwarder stays up. The forwarder keeps the host's network and holds no other descriptor. It connects each connection to the gateway and copies bytes both ways, with no TLS and no parsing. Inside, the gateway's own address and the internet are unreachable. The forwarder ignores the block's group signals and dies with the launcher.
- **Added:** `rusty_libc::socket::set_interface_up`.
- **Added:** the spike prompt for the Claude subscription login through the gateway: `docs/projects/let-em-loose/1412-gateway-oauth-spike.md`. Nano runs it; no agent does.
- **Known limitations:** orch doesn't write `net` yet (S4). Without the model route, the CLI couldn't reach its model, so builders keep v0's IPv4/IPv6 egress until S4 lands.
