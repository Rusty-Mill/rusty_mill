# Pair a device by QR code (C57, card #686): design note

Status: Slices 1-3 built; slice 4a (shared core) in PR #2181; slice 5 (remote over ssh, `RUSTY_MUX_PAIR_SSH`) built, stacked on it; slice 4b (GUI palette "Pair a device" with a painted QR) built, stacked on that. Nano said "Go" on card #686 on 2026-12-07 (rusty_term D514); card #276's manual tailnet check and Dottius's review still apply. Remote minting (slice 5) runs `rusty-mux-ctl pair` on the server host over ssh/bridge, no new wire message (D515, D229). The GUI modal (slice 4b) is not blocked on C59. PQ1-PQ3 answered.
Labels P1-P6 and PQ1-PQ3 below are provisional, not pack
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
   token, keeps only its SHA-256, name, the expected principal, expiry and a `once` flag in the one pairing state file
   (P5; 0600, same module `rusty_mux_script::token`). Default
   lifetime 5 minutes, at most 1 hour. It is printed once, never logged.
2. **QR payload (P2).** `rustymux://pair?h=HOST:PORT&t=HEX` (the token as 64 hex digits, as `token create` shows one; no base64 crate needed) plus, on a TLS listener,
   `&f=<cert SHA-256>` so the phone pins on first use (D235). About 110 bytes (about 180 with the fingerprint): QR version 6 to 9,
   level L, byte mode. The terminal prints it in half-block characters; `--png` is out of
   scope. The same text is shown as a link for a device with no camera.
3. **Two paths; an enrollment preface for unlisted peers, nothing new for admitted ones (P3).**
   - **Tailnet (recommended).** The phone connects to the `--tailnet` listener. It is
     unlisted, which today means closed; instead, an unlisted peer may send the 32-byte
     pairing token as its first frame. A listed peer sends none, so admitted peers see no new message
     type, no `Features` bit and no change to the stream. The 32-byte enrollment preface is
     a new first frame accepted only from an unlisted tailnet peer (who was closed before);
     whether it counts as a wire value needing the owner's gate is for the reviewer to
     confirm before code. On a valid, unexpired, unused token the server adds the peer's own
     principal (`ts:LOGIN` or `ts-node:NAME`) to the `pairing` state file (P5) as `NAME`, consumes the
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
   list|revoke NAME` removes that principal's line from the `pairing` state file (every
   device of that login), by the same durable replace as P7, and closes its connections.
   The hand-edited `ALLOW` file is never rewritten.
5. **One state file (P5).** Pending tokens and paired principals live in a single `pairing`
   file the server writes (the operator's `ALLOW` file stays hand-edited and is never
   rewritten); it is read with `ALLOW` on reload. A pending line holds the hash, name,
   expected principal and expiry; a paired line holds the principal, the pairing name and
   the date. Every change replaces the whole file, so pending and paired can never disagree.
6. **QR encoder (P6, PQ2).** First-party, in `rusty_mux_script::qr`: byte mode,
   versions 1-10, level L only, about 300 lines, tested against known vectors and the
   modules checked against a reference encoder's (SHA-256 of each) at versions 1-10. No new crate, no dependency.

7. **Redemption is one serialized, durable replace (P7).** One file means one atomic
   step, so no crash or race can leave a spent token usable or a principal admitted without
   its token spent. Under one lock the server (a) verifies token, expiry and the expected
   principal against the pending line; (b) builds the new state with that line removed and
   the paired line added; (c) writes it to a temp file, fsyncs the file, renames it over
   `pairing`, and fsyncs the parent directory; (d) only if every step returned success,
   updates its memory and admits the connection. Admission therefore follows durability of
   the consumption. Any error in (c): the peer is refused and the server marks the state
   *unconfirmed*. Re-reading `pairing` shows only what is visible, not what is durable, so
   the server re-runs the file fsync and the parent-directory fsync until both succeed,
   and until then activates nothing from the file: no principal it adds is admitted (a
   paired principal reconnecting without a token is refused), and no redemption, reload or
   revocation runs. Once both syncs succeed the file is adopted as the truth. The same
   file and directory sync runs once at start before the file is activated, so a state
   that reached the disk cache but not the disk is never trusted. Revocation and expiry
   use the same replace, so revoking a paired principal cannot bring back its token (a
   redeemed token is already gone from the file). Two peers racing for one token meet at
   the lock; the second finds no line and is refused.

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

1. Encoder and `ctl pair` / `pair list|revoke`, the `pairing` state file (pending lines only until slice 2), tests (expiry, single use,
   revoke, bad-token hold, principal mismatch).
2. Server (built; `rusty-mux-server --shared ALLOW --tailnet ADDR:PORT --pairing FILE`, `server/src/enroll.rs`; the injected-write-error cases are unit tests, the rest of the list is covered by kill-free tests only, so a kill at each rename/sync step is still to check): an unlisted tailnet peer may send the enrollment preface and is added to the `pairing` state file; admitted peers are unchanged; revocation closes the revoked principal's connections;
   tests for concurrent redemption of one token (exactly one admitted) and for a kill at
   each step of the replace (before and after the rename and the directory sync; restart
   never restores a spent token, never leaves a principal admitted without its
   authorization), an injected write error at each step (refused, state unconfirmed, nothing
   activated or restored), a failed directory sync followed by a reconnect of the newly
   listed principal (refused until the sync succeeds) and then power loss (old pending
   token and authorization are consistent), and revocation after a failed redemption. Power-loss durability is
   argued from the fsync order and checked on a filesystem that drops unsynced writes,
   not by kill tests alone.
3. Client QR display in the TUI (built; Nano chose, 2026-12-05, that the TUI mints it: prefix `P` or `client run pair` opens an overlay that asks for the principal, shows the consent text, then runs `rusty-mux-ctl pair ... --yes` on this host and draws the QR; the token is dropped on close; needs `RUSTY_MUX_PAIR_FILE` and `RUSTY_MUX_PAIR_ADDRESS`, optionally `RUSTY_MUX_PAIR_FINGERPRINT` and `RUSTY_MUX_CTL`; local servers only, so no new wire message and no new ctl surface); GUI QR display once the client overlay (C59) lands.

## Questions for Nano

Answered "recommend" to all three (2026-11-30, project thread cmsg_014f6o52E2iAAAgMm9v8hh1wFKzm2mz61NBR4hbMnXq8d3, replying to the recommendations in the same thread). The pack's expert maps PQ1-PQ3 to real IDs.

- **PQ1.** Tailnet-identity pairing only, user-wide for untagged devices and disclosed. No returned device-specific credential, so no new message type for admitted peers; the enrollment preface for unlisted peers is the only addition (see P3).
- **PQ2.** First-party QR encoder, no dependency.
- **PQ3.** Default token lifetime 5 minutes, maximum 1 hour.

Still gated before code: card #276 (manual tailnet check) and the arc 5 go for this row.
