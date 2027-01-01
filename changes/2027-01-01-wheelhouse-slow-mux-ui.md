---
category: Fixed
changelog: Wheelhouse no longer freezes its window when a mux server is slow to open a pane or to take a control write.
---
## 2027-01-01 - The window stays live on a slow mux

- **Fixed:** new panes open on a thread of their own (`Source::open_with`), so a server that stalls the handshake (up to 10 s) no longer stops the window handling input; the pane appears when it is open. Control-connection writes are bounded to 5 s, and a stalled one lets the connection go and reconnect. Refs card #2009.
- **Known limitations:** a pane still opening draws as an empty rect; a "connecting" look is a design question (rusty_term Q1071).
