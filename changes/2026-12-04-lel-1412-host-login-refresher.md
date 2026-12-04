---
category: Added
changelog: A user-level timer that makes the host Claude CLI refresh its login shortly before it expires, so the gateway's keyFile always finds a valid token (#1412, Q85).
---
## 2026-12-04 - Let Em Loose #1412: host login refresher

- **Added:** `crates/apps/rusty_agent_gateway/deploy/` with `claude-login-refresh.sh` and a `systemd --user` service and timer. Every 2 minutes it reads only `expiresAt`. Within 10 minutes of expiry it runs one minimal `claude -p` call with the CLI's own login and checks that `expiresAt` moved. It never reads or writes the token. The decision (Nano's choice for Q85) and the build spec are recorded, and Q85 is closed.
- **Verified (local, fake CLI and credentials file):** no file or bad JSON gives `no login` and runs nothing; far from expiry runs nothing; near expiry calls the CLI and logs `refreshed`; a failing CLI logs `not refreshed` and exits 1. No line printed the token.
- **Known limitations:** not installed yet; it goes on BaileyAi by hand after merge. How close to expiry the CLI refreshes is unconfirmed, so the builder switch-over waits for one `refreshed` line logged before the old expiry, and for Nano's yes on running the gateway as a service.
