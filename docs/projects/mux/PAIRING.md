# Pair a device by QR code (C57, card #686): design note

Status: Proposed; PQ1-PQ3 answered. Nothing is built. Owner gates before code: arc 5 go and this row's go,
the QR encoder choice (PQ2), and card #276's manual tailnet check (the board refuses the
card until #276 is Done). Labels P1-P6 and PQ1-PQ3 below are provisional, not pack
IDs: other open PRs overlap the numbers D391-D396 and Q112+, so the pack's expert maps them
to real D and Q IDs when it records Nano's answers, after those PRs land.

## Goal

A signed-in client shows a QR code. A phone or tablet scans it and becomes its own
principal on the server, with no password and no manual allowlist edit.

## Context

- Tailnet peers are named by `Whois` as `ts:LOGIN` or `ts-node:NAME` (C27) and served only
  if the allowlist lists them; an unlisted peer is closed.
- The TLS listener takes a 32-byte token as the first frame, stored as a SHA-256 in a token
  file; the principal is `token:NAME` (#506, D258-D262).
- A QR code is a transport for a secret, so it is only as safe as that secret's lifetime.

## Proposed design

1. **Pairing token (P1).** `rusty-mux-ctl pair NAME --for PRINCIPAL [--ttl 5m]` (`PRINCIPAL` is `ts:LOGIN` or `ts-node:NAME`, required) makes a random 256-bit
   token, keeps only its SHA-256, name, the expected principal, expiry and a `once` flag in a pairing file beside
   the token file (0600, atomic rename, same module `rusty_mux_script::token`). Default
   lifetime 5 minutes, at most 1 hour. It is printed once, never logged.
2. **QR payload (P2).** `rustymux://pair?h=HOST:PORT&t=BASE64URL` plus, on a TLS listener,
   `&f=<cert SHA-256>` so the phone pins on first use (D235). About 100 bytes: QR version 6,
   level L, byte mode. The terminal prints it in half-block characters; `--png` is out of
   scope. The same text is shown as a link for a device with no camera.
3. **Two paths, no wire change (P3).**
   - **Tailnet (recommended).** The phone connects to the `--tailnet` listener. It is
     unlisted, which today means closed; instead, an unlisted peer may send the 32-byte
     pairing token as its first frame. A listed peer sends none, so existing clients see
     nothing new. On a valid, unexpired, unused token the server adds the peer's own
     principal (`ts:LOGIN` or `ts-node:NAME`) to the allowlist as `NAME`, consumes the
     token, and serves the connection. The durable credential is the tailnet identity, so
     nothing secret is returned to the device.
   - **Scope is the identity, not the device.** An untagged phone is named `ts:LOGIN`, the
     user's login, so pairing admits every device of that login and revoking it removes
     them all. Only a tagged node (`ts-node:NAME`) is device-scoped. The pairing step
     therefore says which it grants before the token is made: `pair NAME --for ts:LOGIN` prints
     "admits ts:LOGIN (all devices of this login), with account-level power", or for
     `ts-node:NAME` "this node only", and the owner must confirm with `--yes`. The named
     principal is stored with the pending token and redemption must match it: a peer whose
     `Whois` principal differs is refused, counts as a bad token, and leaves the token
     unused. Device-scoped pairing for an untagged phone needs a
     device-specific credential (PQ1 option 2, a wire change).
   - **TLS token listener.** A pairing token is a `token:NAME` that expires. It cannot be
     single-use there, since the device needs a durable secret and returning one needs a
     wire message. Left out of slice 1 (PQ1).
4. **Single use, expiry, revocation (P4).** The server compares in constant time, deletes
   the entry on first success or at expiry, and allows 3 bad tokens per source before a
   5-minute hold. `rusty-mux-ctl pair list|revoke NAME` shows pending tokens; `paired
   list|revoke NAME` removes a paired principal's allowlist line (every device of that login), and a SIGHUP reload closes
   its connections (as for any allowlist change).
5. **Allowlist file (P5).** Paired lines go in a separate `paired` file the server writes
   (the operator's `ALLOW` file stays hand-edited and is never rewritten). It is read with
   `ALLOW` on reload. Each line names the principal, the pairing name and the date.
6. **QR encoder (P6, PQ2).** First-party, in `rusty_mux_script::qr`: byte mode,
   versions 1-10, level L/M, about 250 lines, tested against known vectors and a round
   trip through a reference decoder in dev tests only. No new crate, no dependency.

7. **Redemption is one serialized, recoverable operation (P7).** Admission and consuming
   the token are two files, so a crash or a race must not leave a spent token usable or a
   principal admitted without its token spent. The server takes one lock for the whole
   operation and does, in order: (a) verify token, expiry and the expected principal against
   the pending entry; (b) write the new `paired` file and the pending file with the entry
   removed, each to a temp file, fsync, and atomic rename, `paired` first; (c) only after
   both renames succeed, admit the connection. Recovery on start: a pending entry whose
   principal is already in `paired` is dropped (the crash fell between the renames), so a
   spent token never comes back, and a principal appears in `paired` only with a recorded
   pairing name, expiry and date, never without an authorization that existed. Two peers
   redeeming the same token race for the lock; the second finds the entry gone and is
   refused. Any write error refuses the peer and keeps the pending entry.

## Threat model

- A photographed or shoulder-surfed QR is usable only until it expires or is used once;
  the first scan wins and a later scan of the same token is refused. A different device of an
  already admitted login needs no token at all (see scope above).
- A peer on the tailnet who is not in the allowlist can only try 3 tokens per source.
- Admission is account-level power: blocks run as the server's account, so the enrollment
  consent discloses this, as shared mode does (SHARED-MODE, D232). Block ownership and attach
  limits are not account isolation.
- Out of scope: a hostile local root, and a phone that is already compromised.

## Slices

1. Encoder and `ctl pair` / `pair list|revoke`, the pairing file, tests (expiry, single use,
   revoke, bad-token hold, principal mismatch).
2. Server: unlisted tailnet peer may pair; `paired` file; reload closes revoked devices;
   tests for concurrent redemption of one token (exactly one admitted) and for a kill at
   each point between the two renames and after them (restart never restores a spent
   token, never leaves a principal admitted without its authorization).
3. Client QR display in the TUI; GUI QR display once the client overlay (C59) lands.

## Questions for Nano

Answered "recommend" to all three (2026-11-30, project thread cmsg_014f6o52E2iAAAgMm9v8hh1wFKzm2mz61NBR4hbMnXq8d3, replying to the recommendations in the same thread). The pack's expert maps PQ1-PQ3 to real IDs.

- **PQ1.** Tailnet-identity pairing only, user-wide for untagged devices and disclosed. No returned device-specific credential, so no wire change.
- **PQ2.** First-party QR encoder, no dependency.
- **PQ3.** Default token lifetime 5 minutes, maximum 1 hour.

Still gated before code: card #276 (manual tailnet check) and the arc 5 go for this row.
