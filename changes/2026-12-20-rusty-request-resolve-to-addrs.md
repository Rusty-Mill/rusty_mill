---
category: Added
changelog: rusty_request `ClientBuilder::resolve_to_addrs` connects a host at caller-validated addresses, skipping DNS.
---
## 2026-12-20 - rusty_request: pin a host to validated addresses

- **Added:** `ClientBuilder::resolve_to_addrs(host, addrs)`. Requests to `host` connect to `addrs` (the URL's port) without DNS, so a caller that checked where a name points (webhook SSRF protection) cannot be sent to a rebound address. TLS name and `Host` header are unchanged. This is what lets rusty_a2a's push delivery leave `reqwest` (card #1323).
- **Known limitations:** applies to the dialed hop only; with a proxy configured, the pin matches the proxy's host.
