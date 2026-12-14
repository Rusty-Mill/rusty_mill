---
category: Fixed
changelog: rusty_mux port forwards listen on a free local port, so a forward to a dead port on the same machine no longer dials back into itself.
---
## 2026-12-13 - rusty_mux forward: no same-number local port (D1090)

- **Fixed:** with client and server on one host and nothing listening on the
  remote port, the client bound that same number and the server's dial reached
  it again, chaining connections and holding the port. A forward now listens on
  any free loopback port unless LOCAL is given (card #1584).
