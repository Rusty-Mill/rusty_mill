---
category: Added
changelog: A user-level timer that tries to make the host Claude CLI refresh its login shortly before it expires, at most 5 calls per expiry (#1412, Q85). Not yet verified live that the call refreshes before expiry.
---
## 2026-12-04 - Let Em Loose #1412: host login refresher

- **Added:** `crates/apps/rusty_agent_gateway/deploy/` with `claude-login-refresh.sh` and a `systemd --user` service and timer. Every 2 minutes it reads only `expiresAt`. Within 10 minutes of expiry it runs one minimal `claude -p` call with the CLI's own login and checks that `expiresAt` moved. Each `expiresAt` gets at most 5 calls, counted in its state directory so restarts don't reset the count. It never reads or writes the token. The decision (Nano's choice for Q85) and the build spec are recorded, and Q85 is closed.
- **Verified (`claude-login-refresh.test.sh`, fake CLI and synthetic credentials only):** no login or bad JSON runs nothing; far from expiry runs nothing; success logs `refreshed` and clears the count; a CLI that doesn't refresh logs `not refreshed` five times, then `exhausted` with no more calls; a new `expiresAt` starts a fresh budget; a count file that is empty, malformed or (when not run as root) unreadable makes no call; an unwritable state directory stops before any call. No output contained the token. Not verified live: whether the call makes the real CLI refresh before expiry.
- **Known limitations:** not installed yet; it goes on BaileyAi by hand after merge. How close to expiry the CLI refreshes is unconfirmed, so the builder switch-over waits for one `refreshed` line logged before the old expiry, and for Nano's yes on running the gateway as a service.
