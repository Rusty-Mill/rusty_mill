# Offline canonical read with an independently retained floor

Home: this path on main after integration. Source-only follow-up to draft #2419.
The private P1B library gains `read_with_durable_floor`, not a registered route or
new authority. Nothing invokes it against production or discovers a signing key.

The caller supplies the already-configured canonical journal, existing key/policy,
an already-existing separate private floor path, exact operation, coverage and
clock. The floor contains only epoch, sequence, prefix signature and observed
time. It cannot issue or replace an owner authorization. Journal verification,
effective grant/revocation, identity, scope and expiry stay in the existing
`Lifecycle`; no second evaluator or journal is introduced.

An exclusive sibling floor lock covers floor read, authenticated current-journal
verification and atomic private floor publication. It precedes the existing
journal lock. The current projection is returned only after floor persistence.
Revocation or another negative read still retains a successfully authenticated
higher prefix/time anchor before returning failure. A failed/uncertain floor
commit returns no projection. Every successful read repeats the existing private
atomic publication, including an equal floor at the same timestamp: visibility
after rename does not prove a previous parent-directory sync succeeded. Repeated
uncertain commits keep returning no evidence until publication confirms durability.
Reopening verifies both retained stores. Missing
floors are never initialized; leftover crash locks fail closed and are never
removed automatically. The configured parent directories and retained floor must
remain independently protected from journal backup/restore; losing all anchors
is still undetectable and does not provide recovery assurance.

The actual durable-read result runs through the existing Rust-to-Python P1B
boundary/service/evaluator/ledger regression. Additional disposable tests cover
revocation, stale replicas, a restored old journal, clock rollback, missing floor,
floor commit failure, visible replacement before parent sync with repeated same-clock
equal-floor retries, lost acknowledgement after durable replacement, retained
epoch/prefix checks across reopening, and a retained crash lock. Reads leave journal bytes intact.

```sh
cargo test -p rusty_mill_board --lib owner_authority
cargo clippy -p rusty_mill_board --all-targets -- -D warnings
```

No real floor, key, policy, epoch, grant or journal is created or migrated. No
production transport/caller, signer, permission, observation or queue change is
installed. The Python `_CanonicalAuthority` remains the existing consumer of the
authenticated current projection; its memory cache is not the durable floor.
