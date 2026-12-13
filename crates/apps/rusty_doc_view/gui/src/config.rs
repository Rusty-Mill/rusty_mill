//! Explicit configuration: which hosts a doc window may load. Read from
//! `config.json` in the app config directory; absent means the defaults.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use doc_view_app::{NavPolicy, PolicyError};
use serde::Deserialize;

/// Hosts the spike showed are enough for email sign-in and rendering (card #1591).
const DEFAULT_HOSTS: [&str; 2] = ["claude.ai", "*.claude.ai"];

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read config: {0}")]
    Io(String),
    #[error("config.json is invalid: {0}")]
    Parse(String),
    #[error(transparent)]
    Policy(#[from] PolicyError),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    allowed_hosts: Option<Vec<String>>,
}

/// Loads the navigation policy from `path`, or the defaults when it is missing.
pub fn load_policy(path: &Path) -> Result<NavPolicy, ConfigError> {
    let hosts = match fs::read_to_string(path) {
        Ok(text) => {
            let raw: Raw =
                serde_json::from_str(&text).map_err(|e| ConfigError::Parse(e.to_string()))?;
            raw.allowed_hosts
        }
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(ConfigError::Io(e.to_string())),
    };
    let hosts = hosts.unwrap_or_else(|| DEFAULT_HOSTS.map(String::from).to_vec());
    Ok(NavPolicy::new(hosts)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use doc_view_app::{decide, NavDecision};
    use url::Url;

    fn temp(name: &str, body: Option<&str>) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("doc-view-cfg-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("config.json");
        if let Some(b) = body {
            fs::write(&path, b).expect("write");
        }
        path
    }

    fn verdict(policy: &NavPolicy, url: &str) -> NavDecision {
        decide(&Url::parse(url).expect("url"), policy)
    }

    #[test]
    fn missing_file_gives_the_defaults() {
        let p = load_policy(&temp("none", None)).expect("defaults");
        assert_eq!(verdict(&p, "https://claude.ai/x"), NavDecision::Allow);
        assert_eq!(
            verdict(&p, "https://example.org/"),
            NavDecision::OpenExternal
        );
    }

    #[test]
    fn configured_hosts_replace_the_defaults() {
        let p = load_policy(&temp(
            "custom",
            Some(r#"{"allowed_hosts":["accounts.example.com"]}"#),
        ))
        .expect("ok");
        assert_eq!(
            verdict(&p, "https://accounts.example.com/"),
            NavDecision::Allow
        );
        assert_eq!(verdict(&p, "https://claude.ai/"), NavDecision::OpenExternal);
    }

    #[test]
    fn bad_config_is_an_error() {
        assert!(matches!(
            load_policy(&temp("junk", Some("nope"))),
            Err(ConfigError::Parse(_))
        ));
        assert!(matches!(
            load_policy(&temp("extra", Some(r#"{"hosts":[]}"#))),
            Err(ConfigError::Parse(_))
        ));
        assert!(matches!(
            load_policy(&temp("badhost", Some(r#"{"allowed_hosts":["https://x"]}"#))),
            Err(ConfigError::Policy(_))
        ));
    }
}
