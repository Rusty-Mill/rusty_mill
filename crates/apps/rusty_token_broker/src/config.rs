//! Configuration: parsing and validation are pure ([`Config::parse`]); the
//! file-system checks (mode, PEM) are in [`load`]. The process refuses to
//! start on any [`ConfigError`].

use crate::clock::parse_rfc3339;
use crate::jwt::SigningKey;
use rusty_tls::TlsAcceptor;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

/// Default GitHub API base URL.
pub const DEFAULT_GITHUB_API: &str = "https://api.github.com";

/// Why the configuration was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum ConfigError {
    /// A file could not be read.
    Unreadable {
        /// The file.
        path: PathBuf,
        /// The OS reason.
        reason: String,
    },
    /// The config or key file is readable by group or others.
    BadMode {
        /// The file.
        path: PathBuf,
        /// Its permission bits.
        mode: u32,
    },
    /// The TOML is malformed or has an unknown field.
    Parse(String),
    /// A rule in the work order is broken (see the message).
    Invalid(String),
    /// The TLS certificate or key is not usable.
    Tls(String),
    /// An App's PEM is not a usable RSA key.
    Key {
        /// The family whose key failed.
        family: String,
        /// The reason, without key material.
        reason: String,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, reason } => {
                write!(f, "cannot read {}: {reason}", path.display())
            }
            Self::BadMode { path, mode } => write!(
                f,
                "{} has mode {:o}; it must not be accessible to group or others (use 0600)",
                path.display(),
                mode & 0o777
            ),
            Self::Parse(m) => write!(f, "config is not valid: {m}"),
            Self::Invalid(m) => write!(f, "config is not valid: {m}"),
            Self::Tls(m) => write!(f, "TLS identity is not usable: {m}"),
            Self::Key { family, reason } => {
                write!(f, "key for app {family:?} is not usable: {reason}")
            }
        }
    }
}

impl std::error::Error for ConfigError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    listen: String,
    kill_switch_file: PathBuf,
    audit_log: PathBuf,
    // Refused unless tests or the `test-hooks` feature allow it; see
    // `Config::parse_with`.
    #[serde(default)]
    github_api: Option<String>,
    #[serde(default)]
    behind_tls_terminator: bool,
    #[serde(default)]
    tls_cert_path: Option<PathBuf>,
    #[serde(default)]
    tls_key_path: Option<PathBuf>,
    apps: BTreeMap<String, RawApp>,
    #[serde(default)]
    bearers: Vec<RawBearer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawApp {
    app_id: u64,
    installation_id: u64,
    key_path: PathBuf,
    permissions: BTreeMap<String, String>,
    repos: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBearer {
    name: String,
    sha256: String,
    family: String,
    valid_from: String,
    valid_to: String,
}

/// One agent family's GitHub App.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    /// The App id (`iss` of the JWT).
    pub app_id: u64,
    /// The installation to mint tokens for.
    pub installation_id: u64,
    /// Where the PEM key is read from at start.
    pub key_path: PathBuf,
    /// Permissions sent on every mint; never taken from a request.
    pub permissions: BTreeMap<String, String>,
    /// Allowed `owner/name` repos, as spelled here (the canonical case).
    pub repos: Vec<String>,
}

/// A bearer the broker accepts, stored as a hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bearer {
    /// Label used in the audit log.
    pub name: String,
    /// SHA-256 of the bearer string.
    pub sha256: [u8; 32],
    /// The family (key of `apps`) this bearer may mint for.
    pub family: String,
    /// First valid second (Unix, inclusive).
    pub valid_from: i64,
    /// Last valid instant (Unix, exclusive).
    pub valid_to: i64,
}

impl Bearer {
    /// Whether `now` lies in `[valid_from, valid_to)`.
    pub fn is_valid_at(&self, now: i64) -> bool {
        self.valid_from <= now && now < self.valid_to
    }
}

/// A validated configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Address to listen on.
    pub listen: SocketAddr,
    /// A file whose existence turns mints off.
    pub kill_switch_file: PathBuf,
    /// JSON-lines audit log.
    pub audit_log: PathBuf,
    /// GitHub API base URL; [`DEFAULT_GITHUB_API`] outside tests.
    pub github_api: String,
    /// Set when a TLS terminator fronts this plain-HTTP listener; required
    /// to listen on a non-loopback address.
    pub behind_tls_terminator: bool,
    /// PEM certificate chain this process serves TLS with; set together with
    /// `tls_key_path`, or not at all.
    pub tls_cert_path: Option<PathBuf>,
    /// PEM private key for `tls_cert_path`; read only if mode 0600.
    pub tls_key_path: Option<PathBuf>,
    /// Apps by family.
    pub apps: BTreeMap<String, AppConfig>,
    /// Accepted bearers.
    pub bearers: Vec<Bearer>,
}

/// A configuration plus the keys read from its PEM files.
pub struct Loaded {
    /// The validated config.
    pub config: Config,
    /// Signing key per family.
    pub keys: BTreeMap<String, SigningKey>,
    /// The TLS acceptor built from `tls_cert_path` and `tls_key_path`, when
    /// both are set. Holds the key; has no `Debug`.
    pub tls: Option<TlsAcceptor>,
}

/// Whether `s` is `owner/name` with each part non-empty `[A-Za-z0-9._-]`.
pub fn is_repo_slug(s: &str) -> bool {
    let ok = |p: &str| {
        !p.is_empty()
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    matches!(s.split_once('/'), Some((o, n)) if ok(o) && ok(n))
}

fn invalid(m: impl Into<String>) -> ConfigError {
    ConfigError::Invalid(m.into())
}

impl Config {
    /// Parse and validate TOML text. No file access.
    ///
    /// # Errors
    /// [`ConfigError::Parse`] or [`ConfigError::Invalid`]: a bad listen
    /// address, an app with no repos or permissions, a bearer with an
    /// unknown family or a bad hash or time, or two bearers with the same
    /// name or hash whose validity windows overlap.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        Self::parse_with(text, cfg!(any(test, feature = "test-hooks")))
    }

    /// Like [`Config::parse`], with the test-only `github_api` key allowed
    /// or refused explicitly. A listen address that is not loopback is
    /// refused unless TLS is configured (`tls_cert_path` and `tls_key_path`
    /// together) or `behind_tls_terminator = true`, because otherwise the
    /// server speaks plain HTTP and bearers would cross the network in the
    /// clear. Only one of the two TLS paths, or both TLS paths and
    /// `behind_tls_terminator`, is refused.
    ///
    /// # Errors
    /// As [`Config::parse`], plus `github_api` when `allow_github_api` is
    /// false.
    pub fn parse_with(text: &str, allow_github_api: bool) -> Result<Self, ConfigError> {
        let raw: RawConfig = toml::from_str(text).map_err(|e| ConfigError::Parse(e.to_string()))?;
        if raw.github_api.is_some() && !allow_github_api {
            return Err(invalid("github_api is not allowed outside tests"));
        }
        let listen = raw
            .listen
            .parse::<SocketAddr>()
            .map_err(|e| invalid(format!("listen {:?}: {e}", raw.listen)))?;
        let tls = match (&raw.tls_cert_path, &raw.tls_key_path) {
            (Some(_), Some(_)) => true,
            (None, None) => false,
            _ => {
                return Err(invalid(
                    "tls_cert_path and tls_key_path must be set together or not at all",
                ))
            }
        };
        if tls && raw.behind_tls_terminator {
            return Err(invalid(
                "behind_tls_terminator = true says a terminator fronts a plain-HTTP listener; \
                 it contradicts tls_cert_path and tls_key_path (this process terminates TLS)",
            ));
        }
        if !listen.ip().is_loopback() && !tls && !raw.behind_tls_terminator {
            return Err(invalid(format!(
                "listen {listen} is not loopback and the server would speak plain HTTP; \
                 configure tls_cert_path and tls_key_path, or set behind_tls_terminator = true \
                 only if a TLS terminator fronts it"
            )));
        }
        let mut apps = BTreeMap::new();
        for (family, app) in raw.apps {
            apps.insert(family.clone(), validate_app(&family, app)?);
        }
        if apps.is_empty() {
            return Err(invalid("no [apps.*] table"));
        }
        let mut bearers = Vec::new();
        for b in raw.bearers {
            bearers.push(validate_bearer(b, &apps)?);
        }
        check_overlaps(&bearers)?;
        Ok(Self {
            listen,
            kill_switch_file: raw.kill_switch_file,
            audit_log: raw.audit_log,
            github_api: raw
                .github_api
                .unwrap_or_else(|| DEFAULT_GITHUB_API.to_string()),
            behind_tls_terminator: raw.behind_tls_terminator,
            tls_cert_path: raw.tls_cert_path,
            tls_key_path: raw.tls_key_path,
            apps,
            bearers,
        })
    }
}

fn validate_app(family: &str, app: RawApp) -> Result<AppConfig, ConfigError> {
    if app.repos.is_empty() {
        return Err(invalid(format!("apps.{family}.repos is empty")));
    }
    if let Some(bad) = app.repos.iter().find(|r| !is_repo_slug(r)) {
        return Err(invalid(format!(
            "apps.{family}.repos: {bad:?} is not owner/name"
        )));
    }
    if app.permissions.is_empty() {
        return Err(invalid(format!("apps.{family}.permissions is empty")));
    }
    if let Some((k, v)) = app
        .permissions
        .iter()
        .find(|(_, v)| !matches!(v.as_str(), "read" | "write"))
    {
        return Err(invalid(format!(
            "apps.{family}.permissions.{k}: {v:?} is not read or write"
        )));
    }
    Ok(AppConfig {
        app_id: app.app_id,
        installation_id: app.installation_id,
        key_path: app.key_path,
        permissions: app.permissions,
        repos: app.repos,
    })
}

fn validate_bearer(
    b: RawBearer,
    apps: &BTreeMap<String, AppConfig>,
) -> Result<Bearer, ConfigError> {
    let name = b.name;
    if name.is_empty() || name == "unknown" {
        return Err(invalid(format!("bearer name {name:?} is not allowed")));
    }
    if !apps.contains_key(&b.family) {
        return Err(invalid(format!(
            "bearer {name:?} has unknown family {:?}",
            b.family
        )));
    }
    let sha256 = rusty_hex::decode_array::<32>(&b.sha256)
        .map_err(|_| invalid(format!("bearer {name:?}: sha256 is not 64 hex characters")))?;
    let valid_from = parse_rfc3339(&b.valid_from).map_err(|m| invalid(format!("{name}: {m}")))?;
    let valid_to = parse_rfc3339(&b.valid_to).map_err(|m| invalid(format!("{name}: {m}")))?;
    if valid_from >= valid_to {
        return Err(invalid(format!(
            "bearer {name:?}: valid_from is not before valid_to"
        )));
    }
    Ok(Bearer {
        name,
        sha256,
        family: b.family,
        valid_from,
        valid_to,
    })
}

/// Two entries that share a name (they share counters) or a hash (they
/// would be ambiguous) must not be valid at the same time. Different
/// bearers may overlap: that is how a rotation works.
fn check_overlaps(bearers: &[Bearer]) -> Result<(), ConfigError> {
    for (i, a) in bearers.iter().enumerate() {
        for b in &bearers[i + 1..] {
            let same = a.name == b.name || a.sha256 == b.sha256;
            if same && a.valid_from < b.valid_to && b.valid_from < a.valid_to {
                return Err(invalid(format!(
                    "bearers {:?} and {:?} share a name or hash and their windows overlap",
                    a.name, b.name
                )));
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn check_mode(path: &Path) -> Result<(), ConfigError> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::metadata(path).map_err(|e| ConfigError::Unreadable {
        path: path.to_path_buf(),
        reason: e.to_string(),
    })?;
    let mode = meta.permissions().mode();
    if mode & 0o077 != 0 {
        return Err(ConfigError::BadMode {
            path: path.to_path_buf(),
            mode,
        });
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_mode(_path: &Path) -> Result<(), ConfigError> {
    Ok(())
}

fn read(path: &Path) -> Result<String, ConfigError> {
    std::fs::read_to_string(path).map_err(|e| ConfigError::Unreadable {
        path: path.to_path_buf(),
        reason: e.to_string(),
    })
}

/// Read the TLS key (mode 0600, like an App key) and certificate chain and
/// build the acceptor; a key that does not match the certificate is refused
/// here, not at the first connection.
fn load_tls(cert_path: &Path, key_path: &Path) -> Result<TlsAcceptor, ConfigError> {
    check_mode(key_path)?;
    let tls = |m: String| ConfigError::Tls(m);
    let chain = crate::pem::certificate_chain_der(&read(cert_path)?)
        .map_err(|m| tls(format!("{}: {m}", cert_path.display())))?;
    let key = crate::pem::tls_private_key_der(&read(key_path)?)
        .map_err(|m| tls(format!("{}: {m}", key_path.display())))?;
    TlsAcceptor::new(chain, key).map_err(|e| tls(e.to_string()))
}

/// Read, check and parse the config at `path`, then read every App's key
/// and, when configured, the TLS identity.
///
/// # Errors
/// Any [`ConfigError`]: a missing file, a mode that is not 0600-like (config
/// and App and TLS key files), invalid contents, or an unreadable or unusable
/// PEM.
pub fn load(path: &Path) -> Result<Loaded, ConfigError> {
    check_mode(path)?;
    let config = Config::parse(&read(path)?)?;
    let mut keys = BTreeMap::new();
    for (family, app) in &config.apps {
        check_mode(&app.key_path)?;
        let pem = read(&app.key_path)?;
        let key = SigningKey::from_pem(&pem).map_err(|reason| ConfigError::Key {
            family: family.clone(),
            reason,
        })?;
        keys.insert(family.clone(), key);
    }
    let tls = match (&config.tls_cert_path, &config.tls_key_path) {
        (Some(cert), Some(key)) => Some(load_tls(cert, key)?),
        _ => None,
    };
    Ok(Loaded { config, keys, tls })
}
