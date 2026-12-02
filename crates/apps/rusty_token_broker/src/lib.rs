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
//!   documented seam in [`server`]: this server speaks plain HTTP.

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
