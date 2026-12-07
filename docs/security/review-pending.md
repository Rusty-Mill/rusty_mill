# Crates marked "review pending": status and review order

Date: 2026-12-07, at `main` `bf6d9c22`. Card: Mill Board #29. Report only: no code, label or
gate is changed by this file.

## 1. Answer first

- The literal "review pending" label sits on **five crates**: the native-crypto stages
  `rusty_ct_check`, `rusty_sha2`, `rusty_pk`, `rusty_aead` (in
  [CRYPTO-REPLACEMENT-PLAN.md](../research/CRYPTO-REPLACEMENT-PLAN.md) section 0 and the
  2026-10-08 `CHANGELOG.md` entries), and one non-crypto item, `rusty_multimodal_db`'s
  metrics HTTP listener (ADR-0069).
- **The crypto labels are stale.** On 2026-10-23 the owner attested "all reviews were
  completed" for HMAC/HKDF, ChaCha20-Poly1305, X25519, the Montgomery core, the comparison
  and wiping helpers, the `rusty_tls` seam and AES-GCM (plan section 11b, #871 comment
  6355620568). Signing and PKCS#8 have the owner's S5 review at `7a3267f5a`. None of these
  records names the method or findings, and only S5 names a commit.
- **The real gap has moved to the consumers.** Every primitive was "not wired into any
  consumer" when labelled. Since then four consumers put them on live paths, written by
  Claude and reviewed, if at all, by Claude. No review of them is on record. They come first.
- The accepted risk in [autonomy-policy.md](../super-board/autonomy-policy.md) (robot merges
  crypto unread) no longer applies as written: `merge_policy.default` is `human` with
  handoff to `dottiusmaximus`, and agents do not merge (AGENTS.md, 2026-10-27). The
  same-model-family risk still applies to every row below.

## 2. What CONTRIBUTING.md requires

CONTRIBUTING.md asks for one approval from someone other than the author when one is
reasonably available, and says security-sensitive changes (secret or credential handling)
"should still wait for an independent reviewer when one can be found within a reasonable
time". It does not mention model families or external audit. Two owner decisions narrow it
for crypto: plan D4, "no second reviewer" for ECDH and AES-GCM (2026-10-10), and S5, the
owner alone reviews signing (2026-10-24, #981 comment 6385229428).

Every commit and review here posts as `baileyrd`, so GitHub cannot tell an owner review
from an agent's. A review only counts as one here when its record names the reviewer, the
commit, the scope and what was found. The "Needs" column proposes:

- **Owner**: the owner, recorded with commit, scope and findings (D4/S5 already allow
  this alone).
- **Other family**: a source review by a non-Claude model (Codex reviewed #540 and #651).
  It is evidence, not a substitute for the owner's row (plan section 11b).
- **External**: a paid or community audit. No rule requires one. It is proposed only
  where a remote, unauthenticated peer reaches the code.

## 3. Inventory

"Written by" is the `Co-Authored-By` trailers on the paths. All commits are authored as
the owner's account.

| # | Crate / code | What it does | Security-sensitive | Exposure | Last change | Written by | Review on record | Needs |
|---|---|---|---|---|---|---|---|---|
| 1 | `rusty_mux` transport, `transport/src/seal.rs` (uses `rusty_aead`) | Seals UDP datagrams `id \| seq \| ct \| tag` with ChaCha20-Poly1305. Nonce comes from a direction bit plus sequence, with a 1024 replay window. | Yes: AEAD keys, nonce uniqueness, replay | Network-facing (UDP) | `4d2b9db45`, 2026-10-30 | Claude Opus 5.5 | None | Owner + other family; external before a public release |
| 2 | `rusty_mux` script, `pairing.rs` and `token.rs` (uses `rusty_sha2`) | Single-use pairing tokens stored as SHA-256, bound to a tailnet principal, with expiry | Yes: authentication | Network-facing (admits peers) | `f04a16dbb`, 2026-12-04 | Claude Sonnet 5.5 | None | Owner + other family |
| 3 | `rusty_mill_board` `receipts.rs` and `rusty_bbp_host` `approval.rs` (use `rusty_pk::ed25519`) | The board signs human-gate approval receipts. `bbp human --approval` accepts a gate only with a receipt that verifies against the committed public key. | Yes: authorization of human gates, signing key at rest | Board is deployed; key on the server | `fb0eef309`, 2026-11-26; `e6c1bf3b0`, 2026-11-25 | Claude Opus 5.5, Sonnet 5.5 | None | Owner + other family |
| 4 | `rusty_mux` server, `park.rs` (uses `rusty_aead`) | Seals saved screens at rest under a random key beside the store. It defends a copied file, not a reader of the state directory (its own doc). | Yes: data at rest | Local disk | `e3db3321f`, 2026-11-30 | Claude Sonnet 5.5 | None | Owner |
| 5 | `rusty_tls` `native-crypto` backend (seam plus `rusty_sha2`, `rusty_pk`, `rusty_aead`, `rusty_rand`, `rusty_crypto_key`) | Native TLS 1.3 client crypto in place of `ring` | Yes: TLS | Opt-in feature, default off. Only the `fuzz` and `bogo` harnesses enable it. | `fb68a34e1`, 2026-11-25 (crate) | Claude Sonnet 5.5, Opus 5.5 | Owner attestation 2026-10-23 (seam, AES-GCM); S5 at `7a3267f5a` (signing); automated reviews of #871 and #1020 | Owner record with commit before any default flips |
| 6 | `rusty_pk` | RSA/ECDSA/Ed25519 verify, ECDSA/Ed25519 signing, X25519, ECDH P-256/P-384, PKCS#8 | Yes: crypto primitives | Through rows 1 to 5 | `200dab34a`, 2026-11-03 (evidence script only; code last at `540393e9a`, 2026-10-24) | Claude Opus 5.5, Sonnet 5.5 | Codex rounds on #540; owner review of #572/#576 (ECDH); owner attestation 2026-10-23; S5 | Owner: restate scope and commit so the label can go |
| 7 | `rusty_aead` | ChaCha20-Poly1305; AES-128/256-GCM behind the `aes-gcm` feature | Yes | Through rows 1, 4, 5 | `450c6d074`, 2026-10-23 | Claude Sonnet 5.5 (AES); #540 session (ChaCha) | Codex on #540 and #651; owner attestation 2026-10-23 | As row 6 |
| 8 | `rusty_sha2` | SHA-2, HMAC, HKDF, constant-time tag compare | Yes | Through rows 2, 5; also hashing in `ai_env_fs` | `61dac1cf1`, 2026-10-23 (test names) | Claude (#540 session, no model trailer) | Codex on #540; owner attestation 2026-10-23 | As row 6 |
| 9 | `rusty_ct_check` | Test-only harness: valgrind taint, timing t-test, disassembly audit | No (dev-dependency) | None | `e3266f2ea`, 2026-10-09 | Claude (#540 session) | Codex on #540 | None. Drop the label. |
| 10 | `rusty_multimodal_db` metrics HTTP (ADR-0069) | `GET /metrics` on a separate listener, no auth by the owner's option (a) | Low: read-only counters, but unauthenticated | Network-facing when `SERVER_METRICS_HTTP_ADDR` is set | on `main` since the crates move `c8423476e`, 2026-09-15 | Codex work order | None recorded | Other family. The ADR's "not committed or merged" line is stale. |

Out of scope, noted for completeness:

- `rusty_multimodal_db`'s planner designs say "independent review owed". That is
  correctness, not security.
- `rusty_rand`, `rusty_crypto_key`, `rusty_oauth` and `rusty_oauth_server` carry no label.
  `rusty_rand` and ECDH have the owner-verified review of #572/#576. The plan (section 12)
  says `rusty_oauth`'s P-256 code was skimmed, not audited. A separate card should decide
  whether the OAuth server, which is network-facing and handles credentials, needs the
  same treatment.

## 4. Proposed order

By exposure, shipped and network-facing first:

1. **Row 1, mux datagram sealing.** A remote peer reaches it, and AEAD-over-UDP fails
   badly on one nonce or replay mistake. Check: no sequence reuse across restarts or
   rekeys, direction-bit separation, the replay window edges, key derivation.
2. **Row 2, mux pairing tokens.** Authentication for new peers. Check: token entropy and its
   source, constant-time hash comparison, single use under concurrent redeem,
   expiry.
3. **Row 3, approval receipts.** They authorize human gates. Check: the canonical bytes
   signed, revision binding, signing-key file permissions and rotation.
4. **Row 10, metrics listener.** Unauthenticated network surface, low value. A short
   other-family review and a fix to the stale ADR line.
5. **Row 4, parked screens.** Local only, with its limit already stated.
6. **Rows 6 to 8, primitives.** One owner comment on GitHub naming the commit and scope
   of the 2026-10-23 review would let the stage rows drop "review pending". No new review
   is needed unless the owner wants one.
7. **Row 5, `rusty_tls` native backend.** Default off. Review again with a recorded commit
   before any default or consumer switches to it.
8. **Row 9.** Relabel only.

## 5. Suggested follow-ups (not done here)

- Add the consumer paths in rows 1 to 3 and `crates/foundation/rusty_{pk,aead,sha2}` to
  `merge_policy.always_human` in `.claude/super-board/configs/rusty-mill.json` (it is
  `{}` today), so a robot PR touching them is always flagged for a human.
- Correct the stale lines: the stage-row labels in the crypto plan, "not wired into any
  consumer" in the plan's status, and ADR-0069's "not committed or merged".
- One card per row 1 to 4 review, each done when its record names the reviewer, commit,
  scope and findings.
