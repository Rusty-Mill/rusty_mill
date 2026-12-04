//! The pure checks of `POST /v1/token`: result codes, bearer matching, body
//! validation and the repo allowlist. No I/O, no clock of its own.

use crate::config::{is_repo_slug, Bearer};
use ring::digest::{digest, SHA256};
use serde::Deserialize;

/// Largest request body the broker accepts, in bytes.
pub const MAX_BODY_BYTES: usize = 1024;

/// The refusal codes, in check order (then the two infrastructure ones).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    /// Kill switch file present.
    Disabled,
    /// Missing, unknown, or out-of-window bearer.
    BadBearer,
    /// Wrong content type, oversize or malformed body.
    BadRequest,
    /// Repo not on the family's allowlist.
    RepoNotAllowed,
    /// Hourly cap reached.
    RateLimited,
    /// Live-token cap reached.
    TokenCap,
    /// GitHub (or the network to it) failed.
    GithubError,
    /// The audit log could not be written.
    AuditUnavailable,
}

impl Code {
    /// The string used in the JSON error and the audit `result`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::BadBearer => "bad_bearer",
            Self::BadRequest => "bad_request",
            Self::RepoNotAllowed => "repo_not_allowed",
            Self::RateLimited => "rate_limited",
            Self::TokenCap => "token_cap",
            Self::GithubError => "github_error",
            Self::AuditUnavailable => "audit_unavailable",
        }
    }

    /// The HTTP status.
    pub fn status(self) -> u16 {
        match self {
            Self::Disabled | Self::AuditUnavailable => 503,
            Self::BadBearer => 401,
            Self::BadRequest => 400,
            Self::RepoNotAllowed => 403,
            Self::RateLimited | Self::TokenCap => 429,
            Self::GithubError => 502,
        }
    }

    /// A fixed human message; never carries request or GitHub content.
    pub fn message(self) -> &'static str {
        match self {
            Self::Disabled => "token minting is switched off",
            Self::BadBearer => "bearer is missing, unknown or not valid now",
            Self::BadRequest => "request body is not acceptable",
            Self::RepoNotAllowed => "repository is not allowed for this bearer",
            Self::RateLimited => "hourly mint limit reached",
            Self::TokenCap => "too many live tokens",
            Self::GithubError => "GitHub could not issue a token",
            Self::AuditUnavailable => "audit log is unavailable",
        }
    }
}

/// A validated `POST /v1/token` body.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenRequest {
    /// `owner/name`, as the caller spelled it.
    pub repo: String,
    /// A log label, 1-40 of `[A-Za-z0-9._-]`.
    pub agent: String,
}

/// SHA-256 of `bytes`.
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let d = digest(&SHA256, bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(d.as_ref());
    out
}

/// Equality without an early exit: every byte is always compared.
fn ct_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The token after `Bearer ` in an `Authorization` header value.
pub fn bearer_from_header(header: Option<&str>) -> Option<&str> {
    let value = header?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

/// The configured bearer whose hash matches `presented` and whose window
/// contains `now`. Every entry is compared (constant-time per hash) so the
/// time taken does not reveal which, if any, matched.
pub fn find_bearer<'a>(bearers: &'a [Bearer], presented: &str, now: i64) -> Option<&'a Bearer> {
    let hash = sha256(presented.as_bytes());
    let mut found = None;
    for b in bearers {
        let equal = ct_eq(&b.sha256, &hash);
        if equal && b.is_valid_at(now) {
            found = Some(b);
        }
    }
    found
}

/// The body is not acceptable; the caller answers `bad_request` without detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadRequest;

/// Validate content type, size and shape of the body.
///
/// # Errors
/// [`BadRequest`] for any problem.
pub fn parse_token_request(
    content_type: Option<&str>,
    body: &[u8],
) -> Result<TokenRequest, BadRequest> {
    let media = content_type
        .and_then(|c| c.split(';').next())
        .map(str::trim)
        .unwrap_or("");
    if !media.eq_ignore_ascii_case("application/json") || body.len() > MAX_BODY_BYTES {
        return Err(BadRequest);
    }
    let req: TokenRequest = serde_json::from_slice(body).map_err(|_| BadRequest)?;
    let agent_ok = (1..=40).contains(&req.agent.len())
        && req
            .agent
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if agent_ok && is_repo_slug(&req.repo) {
        Ok(req)
    } else {
        Err(BadRequest)
    }
}

/// The allowlist entry equal to `repo` ignoring ASCII case, as configured.
pub fn canonical_repo<'a>(allowed: &'a [String], repo: &str) -> Option<&'a str> {
    allowed
        .iter()
        .find(|r| r.eq_ignore_ascii_case(repo))
        .map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_header_parsing() {
        assert_eq!(bearer_from_header(Some("Bearer abc")), Some("abc"));
        assert_eq!(bearer_from_header(Some("bearer abc")), Some("abc"));
        assert_eq!(bearer_from_header(Some("Basic abc")), None);
        assert_eq!(bearer_from_header(Some("Bearer ")), None);
        assert_eq!(bearer_from_header(None), None);
    }

    #[test]
    fn body_rules() {
        let ok = br#"{"repo":"a/b","agent":"x.y-z_1"}"#;
        assert!(parse_token_request(Some("application/json"), ok).is_ok());
        assert!(parse_token_request(Some("application/json; charset=utf-8"), ok).is_ok());
        assert!(parse_token_request(Some("text/plain"), ok).is_err());
        assert!(parse_token_request(None, ok).is_err());
        assert!(parse_token_request(Some("application/json"), br#"{"repo":"a/b"}"#).is_err());
        assert!(parse_token_request(
            Some("application/json"),
            br#"{"repo":"a/b","agent":"x","extra":1}"#
        )
        .is_err());
        assert!(parse_token_request(
            Some("application/json"),
            br#"{"repo":"a/b","agent":"has space"}"#
        )
        .is_err());
        assert!(
            parse_token_request(Some("application/json"), br#"{"repo":"a/b","agent":""}"#).is_err()
        );
        let long = format!(r#"{{"repo":"a/b","agent":"{}"}}"#, "a".repeat(41));
        assert!(parse_token_request(Some("application/json"), long.as_bytes()).is_err());
        assert!(
            parse_token_request(Some("application/json"), br#"{"repo":"nope","agent":"x"}"#)
                .is_err()
        );
    }

    #[test]
    fn repo_match_ignores_case_but_is_exact() {
        let allowed = vec!["Rusty-Mill/rusty_mill".to_string()];
        assert_eq!(
            canonical_repo(&allowed, "rusty-mill/RUSTY_MILL"),
            Some("Rusty-Mill/rusty_mill")
        );
        assert_eq!(canonical_repo(&allowed, "Rusty-Mill/rusty_mill2"), None);
        assert_eq!(canonical_repo(&allowed, "Rusty-Mill/rusty"), None);
    }
}
