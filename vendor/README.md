# Temporary dependency source patches

Each directory here is a pinned source patch to a published crate, selected by
the root `[patch.crates-io]` and excluded from workspace membership. It stays
third-party code with its upstream license intact. `sources.json` records the
exact archive, checksum and source revision; `patches/*.patch` is the complete
delta. Run `python3 vendor/verify.py` to download the archives, verify
checksums, apply the patches in a temporary directory and compare every
vendored file. It never writes to the working copies.

## Removed patches

- **aws-sigv4 1.6.0** was removed on 2026-10-29: its only consumer,
  remind-me's `aws-sdk-s3`, left this repository with #1213.
  Rusty-Mill/rusty-remind-me carries its own copy.
- **jsonwebtoken 11.0.0** (RUSTSEC-2026-0387, owner-approved 2026-10-24) was
  removed on 2026-12-07. Upstream jsonwebtoken 12.0.0 moved to the fixed
  RustCrypto stack (`rsa` 0.10, `p256`/`p384` 0.14, `crypto-bigint` 0.7.12,
  `ed25519-dalek` 3), so the root lock no longer holds `crypto-bigint` 0.5 or
  0.7.6. RUSTSEC-2026-0387 stays a hard failure in `deny.toml`. Croc keeps the
  published curve releases it already used.

## SQLite compatibility for RUSTSEC-2026-0459

`sqlx-sqlite` 0.9.0 is patched only in its two manifests: widen
`libsqlite3-sys` from `>=0.30.1, <0.38.0` to `>=0.30.1, <0.40.0`.
This backports the range on [upstream main ae659a0ca4e5e6708e589abc216f734deddb8e29](https://github.com/launchbadge/sqlx/blob/ae659a0ca4e5e6708e589abc216f734deddb8e29/sqlx-sqlite/Cargo.toml#L57).
The standalone lock is regenerated for libsqlite3-sys 0.39.1 as well; Cargo
selects its required bindgen/shlex updates. No SQLx Rust source or runtime
behavior is patched. The original archive,
registry checksum and VCS revision are in `sources.json`; the complete delta
is `patches/sqlx-sqlite.patch`. `python3 vendor/verify.py` verifies all bytes.
Upstream SQLx's own `src/lib.rs` documents widening this range as compatible.

The published driver otherwise blocks rusqlite 0.41 and its patched bundled
SQLite through Cargo's `links = "sqlite3"` uniqueness constraint. Switching
to system SQLite would leave the installed version outside this remediation.
The root lock selects libsqlite3-sys 0.39.1 / SQLite 3.54.1 for both wrappers;
SQLCipher is not enabled. The patched package stays at upstream 0.9.0 and
retains its MIT/Apache licenses. The published archive contains executable
regular files with only `../LICENSE-MIT` and `../LICENSE-APACHE` placeholders,
so this import replaces those two placeholders with the canonical license texts
from the archive's recorded upstream revision
`003b698e99e024f3621b8043a2426fde5b741171`. Their immutable URLs and SHA-256
hashes are recorded in `sources.json` and independently checked by the verifier.
All imported regular files are intentionally normalized to non-executable Git
mode 100644 (local umask may restrict read permissions); Rust
source bytes remain identical to the published archive. These packaging deltas
are included in the reproducible patch, together with the manifest and standalone
lock changes. No security-policy exception is added.

The monorepo maintainer owns this temporary manifest patch. Remove its root
patch, workspace exclusion, vendor directory, source record and patch file
once a published sqlx-sqlite release admits libsqlite3-sys 0.39. Rerun the
shared rusqlite/SQLx WAL integration test and the affected SQLite consumers,
locked all-features metadata and cargo-deny before removing it.

```sh
cargo test --locked -p rusty_sqlite --test sqlite_compat
cargo test --locked -p rusty_sqlite -p rusty-db-sqlite -p rusty_multimodal_db_engine
python3 vendor/verify.py
```
