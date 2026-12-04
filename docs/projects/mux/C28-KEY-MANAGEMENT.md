# C22/C28 key management note

Card #287. Written first, as the card asks; nothing is built until the owner answers the questions at the end. IDs D500-D519 are reserved for this card.

## What is encrypted, and with what

- **Cipher:** ChaCha20-Poly1305 from `rusty_aead` (first-party, RFC 8439, `forbid(unsafe_code)`, no allocation), keys and nonces from `rusty_rand`. Owner choice, 2026-11-30: "First-party AEAD in rusty_tls" (decision card). `rusty_tls` does not export a general sealing API (its AEAD is inside the TLS record layer), so the server takes `rusty_aead` and `rusty_rand` directly: **two new workspace path edges in `rusty_mux_server`, no third-party crate, one `Cargo.lock` line each.** This is the one point that reads two ways; it needs the owner's word (question 1).
- **File format** (`*.park`, replacing the plain checkpoint): `RMPK` `01`, key id (1 byte), 12-byte random nonce, then ciphertext and 16-byte tag. Associated data: the magic, key id and block id, so a file copied to another block fails to open. The plaintext is the RTCP v6 checkpoint the store already writes (`checkpoint::encode`), so a round trip is the same grid (the card's test).
- **Nonce:** 96 random bits per file from `rusty_rand`. A key sees one file per park per block, far under the 2^32 random-nonce bound; a counter would need state that a crash can lose.

## Where the key lives

- One 32-byte random key per server state directory, `<state dir>/keys/parking.key`, mode 0600 in a 0700 directory (the store's `make_private_dir`; the Windows ACL path as the store). Made on first park with `rusty_rand`. Never logged, never in the audit log, never sent to a client, held in memory only while the server runs (`rusty_aead` wipes its copy on drop).
- It sits beside the data it protects, so it defends against a copied or backed-up parked file, not against a reader of the whole state directory as the same user. That is the threat the card names (no plaintext terminal text on disk) and no more; an OS keystore would defend further. Whether one can start unattended depends on the backend: the Windows Credential Manager read does not prompt, so it can; a Linux desktop keyring usually needs a login session, which a service has not got; a passphrase always needs a person (question 2).

## Rotation

The key file holds the current key and the previous one, each with its id. `rusty-mux-ctl` gains no new call: a rotate is `rusty-mux-server --rotate-key` run against a stopped server's state directory, which makes a new key, re-encrypts every parked file under it, then drops the old one. Rotation is resumable, so a stop half way loses nothing: the key file is first rewritten, durably, to hold the new key and the current one (never dropping one a parked file still needs); then each file is re-sealed through a `.tmp` and renamed; only when every file opens under the new key is the old one dropped. Running the rotation again after an interruption resumes with the keys the file already holds and makes no further key while a file still names the older one. A test stops a rotation after some files and re-runs it. A file naming a key id the file does not hold is refused (below).

## A lost or wrong key

A parked file that fails to open (key missing, rotated away, file damaged, wrong block) is **never a crash and never a retry loop**: the server logs one line (block id, reason; no content), leaves the file, and restores that block as C45 restores a block without a screen: its program is not resumed, the block comes back empty. The audit log records a `park-unreadable` entry. A lost key therefore loses parked screens, not sessions.

## What this does not cover

- The **C70 history spool** (up to 64 MB a block, D75) stays plaintext. Parking removes the grid from memory and the screen from the store, not the older lines on disk.
- The store's ordinary periodic checkpoints (C45) are plaintext today: the same screen text, written every few seconds. If only parked files are encrypted, a block is readable on disk as soon as it is un-parked and saved again. Closing that is a change to C45's format (question 3).

## Questions for the owner

1. **Dependencies.** Approve `rusty_aead` and `rusty_rand` as path dependencies of `rusty_mux_server` (first-party, no third-party crate)? Recommended: yes.
2. **Key home.** A random key file beside the state, owner-only (recommended), or wait for an OS-keystore or passphrase design?
3. **Scope of "at rest".** Encrypt parked files only (smallest, matches the card), or also the C45 store's checkpoints and, later, the spool (recommended: the store too, one format; the spool a separate card)?

## Build order once answered

1. `park.rs` (pure): seal/open of a checkpoint with a key, with tests: round trip to an identical grid, a flipped bit fails, a wrong block id fails, no plaintext text in the bytes.
2. Key file: make, load, rotate, tests for modes and a lost key.
3. Parking in `State`: idle timer (`--park-after SECS`, 0 off; a 10-minute default is proposed only and is pending the separate idle-parking decision on #2054, not approved here), park only blocks whose spill is on (spike 5), wake on input, output, attach, resize or any block method, wake latency test against the spike's budget (under 150 µs idle, 16 ms full).
4. Audit entries `park` and `wake` (ids only); CAPABILITIES C22 and C28 done.
