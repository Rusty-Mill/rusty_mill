---
category: Added
changelog: "rusty-mux-ctl pair makes a one-time, expiring pairing token and shows it as a QR code (C57 slice 1)."
---
## 2026-12-02 - C57 pairing, slice 1: QR encoder and `pair`

- **Added:** `rusty_mux_script::qr`, a first-party QR encoder (byte mode, level L, versions 1-10), checked against a reference encoder at every version; `rusty_mux_script::pairing`, the pairing state (pending tokens with expiry and the principal each is for, paired principals; single use; a wrong peer does not spend a token); `rusty-mux-ctl pair NAME --for ts:LOGIN|ts-node:NAME --address HOST:PORT --file PAIRING [--ttl 5m] [--fingerprint HEX] --yes`, `pair list|revoke` and `paired list|revoke`. The token is shown once, as a half-block QR code and a `rustymux://pair` link; only its SHA-256 is kept (file mode 0600).
- **Known limitations:** Nothing redeems a token yet: the server's enrollment preface (slice 2) and the client's QR display (slice 3) are not built, and slice 2 waits on the owner's wire-value confirmation. `ctl` edits the file directly, one writer at a time (a `FILE.lock` file; a second `pair` is refused, and a lock left by a crash is removed by hand); the server becomes its writer in slice 2. No new dependency.
