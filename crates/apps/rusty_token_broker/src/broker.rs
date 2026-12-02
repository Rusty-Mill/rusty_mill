//! The mint flow for `POST /v1/token`: the work order's check order, run
//! against injected effects (clock, GitHub, audit sink), so every branch is
//! testable without a socket. HTTP framing is in [`crate::server`].

use crate::audit::{AuditRecord, AuditSink};
use crate::clock::{format_rfc3339, parse_rfc3339, Clock};
use crate::config::{AppConfig, Bearer, Config};
use crate::github::{GithubApi, MintRequest};
use crate::jwt::SigningKey;
use crate::limits::{Denied, Limiter};
use crate::policy::{
    bearer_from_header, canonical_repo, find_bearer, parse_token_request, sha256, Code,
    TokenRequest,
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// What the HTTP layer hands the broker for one mint request.
#[derive(Debug, Clone, Copy)]
pub struct MintInput<'a> {
    /// `Authorization` header value.
    pub authorization: Option<&'a str>,
    /// `Content-Type` header value.
    pub content_type: Option<&'a str>,
    /// The raw body.
    pub body: &'a [u8],
}

/// What the broker answers: a status, a JSON body and an optional
/// `Retry-After`.
pub struct Reply {
    /// HTTP status.
    pub status: u16,
    /// JSON body.
    pub body: String,
    /// `Retry-After` seconds for the two 429s.
    pub retry_after: Option<u64>,
}

/// The broker: config, keys and effects. Shared by every connection.
pub struct Broker {
    config: Config,
    keys: BTreeMap<String, SigningKey>,
    github: Arc<dyn GithubApi>,
    audit: Arc<dyn AuditSink>,
    clock: Arc<dyn Clock>,
    limiter: Mutex<Limiter>,
    diag: Diag,
}

/// Operator diagnostics sink (stderr by default). Receives fixed text, the
/// bearer's configured name and a token hash prefix; never a token, a
/// bearer secret or a GitHub body.
pub type Diag = Arc<dyn Fn(&str) + Send + Sync>;

fn error_reply(code: Code, retry_after: Option<u64>) -> Reply {
    Reply {
        status: code.status(),
        body: serde_json::json!({
            "error": {"code": code.as_str(), "message": code.message()}
        })
        .to_string(),
        retry_after,
    }
}

/// What is known about a request when it is audited.
struct Subject<'a> {
    bearer: &'a str,
    request: Option<&'a TokenRequest>,
}

impl Broker {
    /// A broker over a validated config, its keys, and the effects.
    pub fn new(
        config: Config,
        keys: BTreeMap<String, SigningKey>,
        github: Arc<dyn GithubApi>,
        audit: Arc<dyn AuditSink>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self::with_limiter(config, keys, github, audit, clock, Limiter::default())
    }

    /// Like [`Broker::new`] with explicit limits (tests use small ones).
    pub fn with_limiter(
        config: Config,
        keys: BTreeMap<String, SigningKey>,
        github: Arc<dyn GithubApi>,
        audit: Arc<dyn AuditSink>,
        clock: Arc<dyn Clock>,
        limiter: Limiter,
    ) -> Self {
        Self {
            config,
            keys,
            github,
            audit,
            clock,
            limiter: Mutex::new(limiter),
            diag: Arc::new(|line| eprintln!("rusty_token_broker: {line}")),
        }
    }

    /// Replace the diagnostics sink (tests capture it).
    #[must_use]
    pub fn with_diag(mut self, diag: Diag) -> Self {
        self.diag = diag;
        self
    }

    /// The validated config this broker runs on.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Run the check order and, if every check passes, mint.
    pub fn mint(&self, input: &MintInput<'_>) -> Reply {
        let now = self.clock.now_unix();
        if kill_switch_engaged(&self.config.kill_switch_file) {
            return self.refuse(
                Code::Disabled,
                now,
                &Subject {
                    bearer: "unknown",
                    request: None,
                },
                None,
            );
        }
        let Some(bearer) = bearer_from_header(input.authorization)
            .and_then(|b| find_bearer(&self.config.bearers, b, now))
        else {
            return self.refuse(
                Code::BadBearer,
                now,
                &Subject {
                    bearer: "unknown",
                    request: None,
                },
                None,
            );
        };
        let Ok(request) = parse_token_request(input.content_type, input.body) else {
            return self.refuse(Code::BadRequest, now, &known(bearer, None), None);
        };
        let subject = known(bearer, Some(&request));
        let Some(app) = self.config.apps.get(&bearer.family) else {
            return self.refuse(Code::RepoNotAllowed, now, &subject, None);
        };
        let Some(repo) = canonical_repo(&app.repos, &request.repo) else {
            return self.refuse(Code::RepoNotAllowed, now, &subject, None);
        };
        let reserved = self.lock_limiter().reserve(&bearer.name, now);
        match reserved {
            Ok(()) => {}
            Err(Denied::Hourly(wait)) => {
                return self.refuse(Code::RateLimited, now, &subject, Some(wait));
            }
            Err(Denied::Live(wait)) => {
                return self.refuse(Code::TokenCap, now, &subject, Some(wait));
            }
        }
        self.mint_reserved(bearer, app, repo, now, &subject)
    }

    /// The part after the caps passed: a place is reserved, GitHub is next.
    fn mint_reserved(
        &self,
        bearer: &Bearer,
        app: &AppConfig,
        repo: &str,
        now: i64,
        subject: &Subject<'_>,
    ) -> Reply {
        // Fail closed before spending a token: if the audit log cannot be
        // written, nothing is minted.
        if self.audit.ready().is_err() {
            self.lock_limiter().release(&bearer.name);
            return error_reply(Code::AuditUnavailable, None);
        }
        let outcome = self.call_github(bearer, app, repo, now);
        let (token, expires_at_text, expires_at, permissions) = match outcome {
            Ok(t) => t,
            Err(code) => {
                self.lock_limiter().release(&bearer.name);
                return self.refuse(code, now, subject, None);
            }
        };
        self.lock_limiter().commit(&bearer.name, now, expires_at);
        let record = AuditRecord {
            ts: format_rfc3339(now),
            bearer: bearer.name.clone(),
            repo: subject.request.map(|r| r.repo.clone()),
            agent: subject.request.map(|r| r.agent.clone()),
            result: "ok".to_string(),
            token_sha256_8: Some(token_hash_prefix(&token)),
        };
        if self.audit.record(&record).is_err() {
            (self.diag)(&format!(
                "audit write failed after a mint: bearer={} token_sha256_8={}",
                bearer.name,
                token_hash_prefix(&token)
            ));
            // The token exists at GitHub but is never released; it expires
            // within the hour and the mint stays counted against the caps.
            return error_reply(Code::AuditUnavailable, None);
        }
        Reply {
            status: 200,
            body: serde_json::json!({
                "token": token,
                "expires_at": expires_at_text,
                "repo": repo,
                "permissions": permissions,
            })
            .to_string(),
            retry_after: None,
        }
    }

    /// Sign, call GitHub, and validate its answer. Every failure is
    /// `github_error`; the detail goes to nobody (GitHub's body can hold
    /// request echoes).
    #[allow(clippy::type_complexity)]
    fn call_github(
        &self,
        bearer: &Bearer,
        app: &AppConfig,
        repo: &str,
        now: i64,
    ) -> Result<(String, String, i64, BTreeMap<String, String>), Code> {
        let key = self.keys.get(&bearer.family).ok_or(Code::GithubError)?;
        let jwt = key
            .sign_app_jwt(app.app_id, now)
            .map_err(|_| Code::GithubError)?;
        let repo_name = repo.split_once('/').map_or(repo, |(_, n)| n);
        let minted = self
            .github
            .create_installation_token(&MintRequest {
                jwt: &jwt,
                installation_id: app.installation_id,
                repo_name,
                permissions: &app.permissions,
            })
            .map_err(|e| {
                (self.diag)(&format!("GitHub mint failed: {}", e.0));
                Code::GithubError
            })?;
        let expires_at = parse_rfc3339(&minted.expires_at).map_err(|_| {
            (self.diag)("GitHub mint failed: expires_at is not RFC 3339");
            Code::GithubError
        })?;
        if minted.token.is_empty() {
            return Err(Code::GithubError);
        }
        let permissions = minted
            .permissions
            .unwrap_or_else(|| app.permissions.clone());
        Ok((minted.token, minted.expires_at, expires_at, permissions))
    }

    /// Audit a refusal and build its reply. If the audit write fails the
    /// answer is `audit_unavailable` instead (fail closed).
    fn refuse(
        &self,
        code: Code,
        now: i64,
        subject: &Subject<'_>,
        retry_after: Option<u64>,
    ) -> Reply {
        let record = AuditRecord {
            ts: format_rfc3339(now),
            bearer: subject.bearer.to_string(),
            repo: subject.request.map(|r| r.repo.clone()),
            agent: subject.request.map(|r| r.agent.clone()),
            result: code.as_str().to_string(),
            token_sha256_8: None,
        };
        if self.audit.record(&record).is_err() {
            return error_reply(Code::AuditUnavailable, None);
        }
        error_reply(code, retry_after)
    }

    fn lock_limiter(&self) -> std::sync::MutexGuard<'_, Limiter> {
        // A poisoned lock still holds consistent counters (each update is
        // a few plain assignments), so keep serving.
        self.limiter
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Whether the kill switch is on. The file existing turns minting off, and
/// so does any failure to find out (a stat error other than not-found), so
/// an unreadable path never fails open.
pub fn kill_switch_engaged(path: &std::path::Path) -> bool {
    // `symlink_metadata` does not follow links, so a dangling symlink at the
    // path still counts as present.
    match std::fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

fn known<'a>(bearer: &'a Bearer, request: Option<&'a TokenRequest>) -> Subject<'a> {
    Subject {
        bearer: &bearer.name,
        request,
    }
}

/// First 8 hex characters of SHA-256 of the token.
fn token_hash_prefix(token: &str) -> String {
    let hex = rusty_hex::encode(&sha256(token.as_bytes()));
    hex[..8].to_string()
}
