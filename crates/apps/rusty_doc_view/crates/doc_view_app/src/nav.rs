use url::Url;

/// What a doc window does with a navigation request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavDecision {
    /// Load it in the doc window.
    Allow,
    /// Hand it to the system browser.
    OpenExternal,
    /// Refuse it.
    Deny,
}

/// A bad entry in the allowed-host list.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid allowed host {0:?}: use a bare host like claude.ai or *.example.com")]
pub struct PolicyError(pub String);

/// Which hosts a doc window may load. Explicit configuration: the list comes
/// from the app's config file. An entry is an exact host (`claude.ai`) or
/// `*.example.com`, which matches subdomains but not `example.com` itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavPolicy {
    exact: Vec<String>,
    suffixes: Vec<String>,
}

impl NavPolicy {
    /// Builds a policy from config entries. Hosts are lowercased; anything
    /// that is not a bare host or `*.` wildcard is rejected.
    pub fn new<I, S>(hosts: I) -> Result<Self, PolicyError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let (mut exact, mut suffixes) = (Vec::new(), Vec::new());
        for raw in hosts {
            let host = raw.as_ref().trim().to_ascii_lowercase();
            match host.strip_prefix("*.") {
                Some(rest) if valid_host(rest) => suffixes.push(format!(".{rest}")),
                None if valid_host(&host) => exact.push(host),
                _ => return Err(PolicyError(raw.as_ref().to_owned())),
            }
        }
        Ok(Self { exact, suffixes })
    }

    fn allows(&self, host: &str) -> bool {
        self.exact.iter().any(|h| h == host)
            || self.suffixes.iter().any(|s| host.ends_with(s.as_str()))
    }
}

fn valid_host(h: &str) -> bool {
    !h.is_empty()
        && !h.starts_with('.')
        && !h.ends_with('.')
        && h.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}

/// Decides a navigation. `Allow` needs https, no credentials, no explicit
/// port and an allowed host; other https links go to the system browser;
/// everything else (http, `file:`, `javascript:`, `data:`, credentials) is denied.
pub fn decide(url: &Url, policy: &NavPolicy) -> NavDecision {
    let plain = url.username().is_empty() && url.password().is_none();
    if url.scheme() != "https" || !plain {
        return NavDecision::Deny;
    }
    match url.host_str() {
        Some(host) if url.port().is_none() && policy.allows(host) => NavDecision::Allow,
        Some(_) => NavDecision::OpenExternal,
        None => NavDecision::Deny,
    }
}
