---
category: Added
changelog: "`backendAuth.keyFile` on `ai` routes reads the provider key from a file and reads it again whenever the file changes (#1412)."
---
## 2026-12-02 - rusty_agent_gateway: `backendAuth.keyFile`

- **Added:** `backendAuth: {keyFile: {path, jsonPointer}}` on `ai` routes. The key comes from an absolute path, either the whole file trimmed or the string at an RFC 6901 pointer, such as the Claude CLI's `/claudeAiOauth/accessToken`. Each request checks the file's metadata and reads it again when its modification time, size or inode changed, so a login the CLI keeps fresh never goes stale, with no restart. The gateway never writes or refreshes it. A file that gives no key stops startup. A later bad change keeps the last good key and is logged once. The key never appears in errors, logs or `Debug` output.
- **Changed:** a `host` route that names `keyFile` is refused at startup, and so is a moderation rule that names or would borrow one.
- **Known limitations:** nothing refreshes the file. Its owner (the host's logged-in CLI) must keep it fresh. Not yet tested against a live login for longer than one token lifetime.
