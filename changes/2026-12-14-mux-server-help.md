---
category: Fixed
changelog: rusty-mux-server --help (or -h) prints the usage and exits instead of starting a server on a socket named "--help".
---
## 2026-12-14 - rusty-mux-server --help

- **Fixed:** a leading `--help` or `-h` was read as the socket name and started
  a server there. It now prints the usage and exits 0 (found in the card #1584
  hands-on check).
