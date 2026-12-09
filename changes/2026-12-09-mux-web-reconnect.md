---
category: Added
changelog: The mux web client reconnects by itself within the server's 30 s grace, keeping its client and lease.
---
## 2026-12-09 - Web client reconnects (C15 W4)

- **Added:** the web client keeps the client id and token from each Welcome and, when the connection drops, reconnects for up to 30 s (D44), taking the same client over so its shares and lease survive; typing asks for the lease again. A test drives the web view over a real server beside a native client and checks both show the same screen, also after a reconnect (D685).
- **Known limitations:** the browser checks need Playwright and run locally, not in CI.
