//! The GitHub side: one call, `POST /app/installations/{id}/access_tokens`.
//! [`GithubApi`] is the seam the broker uses; [`HttpGithub`] is the real
//! implementation over `rusty_http` (and `rusty_tls` for `https`). Failures
//! carry a short reason for the operator, never GitHub's response body.

use rusty_http::body::{self, Framing};
use rusty_http::head::RequestHead;
use rusty_http::sync::SyncTransport;
use rusty_http::{HeaderMap, Method, Url, Version};
use rusty_tls::{TlsConnector, TrustPolicy};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::OnceLock;
use std::time::Duration;

/// Connect, read and write timeout for the GitHub call.
pub const GITHUB_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_HEAD_BYTES: usize = 16 * 1024;
const MAX_RESPONSE_BYTES: u64 = 64 * 1024;

/// What the broker asks GitHub for.
#[derive(Debug, Clone, Copy)]
pub struct MintRequest<'a> {
    /// The App JWT, sent as the bearer.
    pub jwt: &'a str,
    /// The installation to mint for.
    pub installation_id: u64,
    /// The repository name without owner: the only repo the token covers.
    pub repo_name: &'a str,
    /// Permissions to request, from config.
    pub permissions: &'a BTreeMap<String, String>,
}

/// An installation token as GitHub returned it. Deliberately no `Debug`.
pub struct Minted {
    /// The token. Never log it.
    pub token: String,
    /// `expires_at` exactly as GitHub wrote it.
    pub expires_at: String,
    /// The permissions GitHub says the token has, when it says.
    pub permissions: Option<BTreeMap<String, String>>,
}

/// A failed mint; the text is for the operator and holds no GitHub body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubError(pub String);

/// Mints installation tokens.
pub trait GithubApi: Send + Sync {
    /// Ask GitHub for a token.
    ///
    /// # Errors
    /// [`GithubError`] for a network failure, timeout, non-201 answer or an
    /// answer that is not a token.
    fn create_installation_token(&self, req: &MintRequest<'_>) -> Result<Minted, GithubError>;
}

#[derive(Deserialize)]
struct TokenResponse {
    token: String,
    expires_at: String,
    #[serde(default)]
    permissions: Option<BTreeMap<String, String>>,
}

/// The real GitHub client: blocking, one connection per call, no retry.
pub struct HttpGithub {
    base: Url,
    timeout: Duration,
}

impl HttpGithub {
    /// A client for `base_url` (`https://api.github.com`, or `http://...`
    /// for a test server) with [`GITHUB_TIMEOUT`].
    ///
    /// # Errors
    /// A message when `base_url` is not an http(s) URL.
    pub fn new(base_url: &str) -> Result<Self, String> {
        Self::with_timeout(base_url, GITHUB_TIMEOUT)
    }

    /// Like [`HttpGithub::new`] with an explicit timeout.
    ///
    /// # Errors
    /// A message when `base_url` is not an http(s) URL.
    pub fn with_timeout(base_url: &str, timeout: Duration) -> Result<Self, String> {
        let base = Url::parse(base_url).map_err(|e| format!("github_api: {e}"))?;
        Ok(Self { base, timeout })
    }

    fn connect_and_exchange(
        &self,
        target: &str,
        body: &[u8],
        jwt: &str,
    ) -> Result<(u16, Vec<u8>), String> {
        let addr = (self.base.host.as_str(), self.base.port)
            .to_socket_addrs()
            .map_err(|e| format!("resolve {}: {e}", self.base.host))?
            .next()
            .ok_or_else(|| format!("{} has no address", self.base.host))?;
        let sock =
            TcpStream::connect_timeout(&addr, self.timeout).map_err(|e| format!("connect: {e}"))?;
        sock.set_read_timeout(Some(self.timeout))
            .and_then(|()| sock.set_write_timeout(Some(self.timeout)))
            .map_err(|e| e.to_string())?;
        if self.base.scheme == "https" {
            let tls = connector()?
                .connect(sock, &self.base.host)
                .map_err(|e| format!("TLS: {e}"))?;
            exchange(tls, &self.base, target, body, jwt)
        } else {
            exchange(sock, &self.base, target, body, jwt)
        }
    }
}

fn connector() -> Result<&'static TlsConnector, String> {
    static CONNECTOR: OnceLock<Result<TlsConnector, String>> = OnceLock::new();
    CONNECTOR
        .get_or_init(|| TlsConnector::new(&TrustPolicy::default()).map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| format!("TLS is unavailable: {e}"))
}

/// Send one POST and read the status and body.
fn exchange<T: Read + Write>(
    io: T,
    base: &Url,
    target: &str,
    body: &[u8],
    jwt: &str,
) -> Result<(u16, Vec<u8>), String> {
    let mut headers = HeaderMap::new();
    let auth = format!("Bearer {jwt}");
    let length = body.len().to_string();
    let host = base.host_header();
    for (name, value, sensitive) in [
        ("Host", host.as_str(), false),
        ("User-Agent", "rusty_token_broker", false),
        ("Accept", "application/vnd.github+json", false),
        ("X-GitHub-Api-Version", "2022-11-28", false),
        ("Authorization", auth.as_str(), true),
        ("Content-Type", "application/json", false),
        ("Content-Length", length.as_str(), false),
        ("Accept-Encoding", "identity", false),
        ("Connection", "close", false),
    ] {
        let r = if sensitive {
            headers.insert_sensitive(name, value)
        } else {
            headers.insert(name, value)
        };
        r.map_err(|e| format!("building request: {e}"))?;
    }
    let mut transport = SyncTransport::new(io);
    transport
        .write_request_head(&RequestHead {
            method: Method::Post,
            target: target.to_string(),
            version: Version::Http11,
            headers,
        })
        .map_err(|e| format!("sending request: {e}"))?;
    transport
        .write_body(body)
        .map_err(|e| format!("sending body: {e}"))?;
    let head = transport
        .read_response_head(MAX_HEAD_BYTES)
        .map_err(|_| "reading response failed".to_string())?;
    let framing = body::response_framing(&head.headers, &Method::Post, head.status)
        .map_err(|_| "response framing is invalid".to_string())?;
    let bytes = match framing {
        Framing::None => Ok(Vec::new()),
        Framing::ContentLength(n) if n > MAX_RESPONSE_BYTES => {
            return Err("response too large".to_string())
        }
        Framing::ContentLength(n) => transport.read_content_length_body(n, MAX_RESPONSE_BYTES),
        Framing::Chunked => transport.read_request_body(Framing::Chunked, MAX_RESPONSE_BYTES),
        Framing::Close => transport.read_close_delimited_body(MAX_RESPONSE_BYTES),
    }
    .map_err(|_| "reading body failed".to_string())?;
    Ok((head.status.as_u16(), bytes))
}

impl GithubApi for HttpGithub {
    fn create_installation_token(&self, req: &MintRequest<'_>) -> Result<Minted, GithubError> {
        let body = serde_json::json!({
            "repositories": [req.repo_name],
            "permissions": req.permissions,
        })
        .to_string();
        let base_path = self.base.path.trim_end_matches('/');
        let target = format!(
            "{base_path}/app/installations/{}/access_tokens",
            req.installation_id
        );
        let (status, bytes) = self
            .connect_and_exchange(&target, body.as_bytes(), req.jwt)
            .map_err(GithubError)?;
        if status != 201 {
            return Err(GithubError(format!("GitHub answered {status}")));
        }
        let parsed: TokenResponse = serde_json::from_slice(&bytes)
            .map_err(|_| GithubError("GitHub's answer is not a token".to_string()))?;
        Ok(Minted {
            token: parsed.token,
            expires_at: parsed.expires_at,
            permissions: parsed.permissions,
        })
    }
}
