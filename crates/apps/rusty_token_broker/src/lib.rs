//! GitHub App installation-token broker for cloud agent sessions.
//!
//! A session that presents a valid bearer gets a 1 h installation token for
//! one allowlisted repo, so its pushes and PRs are authored by the App bot
//! (design: `docs/projects/millwright/token-broker-design.md`; behaviour:
//! `token-broker-work-order.md`).
//!
//! Layout, pure to effectful:
//! - [`policy`], [`limits`], [`config`] (parse/validate): pure rules, no I/O.
//! - [`jwt`], [`pem`]: RS256 App JWTs on `ring`.
//! - [`broker`]: the check order, over injected [`clock::Clock`],
//!   [`github::GithubApi`] and [`audit::AuditSink`].
//! - [`github`], [`audit`], [`server`], [`signal`]: the I/O edges. TLS is a
//!   `rusty_serve`'s accept wrapper in [`server`] terminates TLS in-process when
//!   configured; otherwise this server speaks plain HTTP.

//!
//! # Configuration
//!
//! TOML, mode 0600, read at start (restart to change). Without TLS the server
//! speaks plain HTTP, so `listen` must then be loopback unless
//! `behind_tls_terminator = true` says an external TLS terminator fronts it.
//! With `tls_cert_path` and `tls_key_path` the broker terminates TLS itself
//! and `listen` may be any address. The two paths are set together or not at
//! all, and they exclude `behind_tls_terminator`. The key file must be mode
//! 0600 like an App key; the certificate chain file (PEM, leaf first) need not
//! be. A key that does not match the certificate stops the start.
//!
//! ```toml
//! listen = "127.0.0.1:8443"        # non-loopback needs TLS or the flag below
//! # tls_cert_path = "/etc/token-broker/tls.crt"   # PEM chain, leaf first
//! # tls_key_path = "/etc/token-broker/tls-key"    # PKCS#8, PKCS#1 or SEC1 PEM, mode 0600
//! # behind_tls_terminator = true   # only with an external terminator, and no tls_* paths
//! kill_switch_file = "/etc/token-broker/disabled"
//! audit_log = "/var/log/token-broker/audit.jsonl"
//! [apps.claude]
//! app_id = 123456
//! installation_id = 7890123
//! key_path = "/etc/token-broker/claude-app-key"   # PKCS#8 or PKCS#1 PEM, mode 0600
//! permissions = { contents = "write", pull_requests = "write", checks = "read", metadata = "read" }
//! repos = ["Rusty-Mill/rusty_mill"]
//! [[bearers]]
//! name = "cloud-env-1"
//! sha256 = "<hex of sha256(bearer)>"
//! family = "claude"
//! valid_from = "2026-12-02T00:00:00Z"
//! valid_to = "2027-03-02T00:00:00Z"
//! ```
//!
//! # Tests
//!
//! The unit tests generate a throwaway RSA key and self-signed certificate
//! with the `openssl` command; `tests/binary.rs` and `tests/tls.rs` (Unix
//! only) also need `kill`. `tests/tls.rs` makes a real TLS request to the
//! binary, trusting only that certificate.

pub mod audit;
pub mod broker;
pub mod clock;
pub mod config;
pub mod github;
pub mod jwt;
pub mod limits;
pub mod pem;
pub mod policy;
pub mod server;
pub mod signal;

#[cfg(test)]
mod tests;

use std::sync::Arc;

/// Build the broker from a loaded config: real GitHub client, file audit
/// log, wall clock.
///
/// # Errors
/// A message when `github_api` is not an http(s) URL.
pub fn build_broker(loaded: config::Loaded) -> Result<Arc<broker::Broker>, String> {
    let github = github::HttpGithub::new(&loaded.config.github_api)?;
    let audit = audit::FileAudit::new(loaded.config.audit_log.clone());
    Ok(Arc::new(broker::Broker::new(
        loaded.config,
        loaded.keys,
        Arc::new(github),
        Arc::new(audit),
        Arc::new(clock::SystemClock),
    )))
}
