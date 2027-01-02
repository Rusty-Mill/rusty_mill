//! What `ssh -G` says a name stands for.

use crate::{Error, Target, printable};

/// A name after the whole SSH config was applied to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// The address `ssh` connects to (`HostName`).
    pub host: String,
    pub user: Option<String>,
    pub port: u16,
    /// `ProxyJump`, first hop first.
    pub jumps: Vec<Destination>,
    /// A `ProxyCommand` carries the connection, so its path is unknown.
    pub proxy_command: bool,
}

/// Where `ssh` is asked to go: a name, and the user and port that overrule
/// its config. One entry of a `ProxyJump` list reads `[user@]host[:port]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Destination {
    pub target: Target,
    pub user: Option<String>,
    pub port: Option<u16>,
}

impl Resolved {
    /// Reads `ssh -G` output: `key value` lines.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let get = |wanted: &str| {
            text.lines()
                .filter_map(|line| line.split_once(' '))
                .find(|(key, _)| key.eq_ignore_ascii_case(wanted))
                .map(|(_, value)| value.trim())
                .filter(|value| !value.is_empty() && *value != "none")
        };
        let host = get("hostname").ok_or_else(|| format_error("no hostname"))?;
        let port = get("port").map_or(Ok(22), |p| {
            p.parse()
                .map_err(|_| format_error(&format!("port `{}`", printable(p))))
        })?;
        let jumps = get("proxyjump")
            .map(|list| list.split(',').map(Destination::parse).collect())
            .unwrap_or(Ok(Vec::new()))?;
        Ok(Self {
            host: printable(host),
            user: get("user").map(printable),
            port,
            proxy_command: jumps.is_empty() && get("proxycommand").is_some(),
            jumps,
        })
    }
}

impl From<Target> for Destination {
    fn from(target: Target) -> Self {
        Self {
            target,
            user: None,
            port: None,
        }
    }
}

impl Destination {
    fn parse(text: &str) -> Result<Self, Error> {
        let text = text.trim();
        let rest = text.strip_prefix("ssh://").unwrap_or(text);
        let (user, rest) = rest
            .rsplit_once('@')
            .map_or((None, rest), |(user, rest)| (Some(printable(user)), rest));
        let (host, port) = split_port(rest);
        let port = port
            .map(|p| {
                p.parse()
                    .map_err(|_| format_error(&format!("jump `{}`", printable(text))))
            })
            .transpose()?;
        Ok(Self {
            target: Target::new(host)?,
            user,
            port,
        })
    }
}

/// `host[:port]`, where an IPv6 address with a port is in brackets and one
/// without may stand alone.
fn split_port(text: &str) -> (&str, Option<&str>) {
    if let Some((host, rest)) = text.strip_prefix('[').and_then(|t| t.split_once(']')) {
        return (host, rest.strip_prefix(':'));
    }
    match text.split_once(':') {
        Some((host, port)) if !port.contains(':') => (host, Some(port)),
        _ => (text, None),
    }
}

fn format_error(why: &str) -> Error {
    Error::Format {
        command: "ssh -G".to_owned(),
        why: why.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_user_port_and_jumps_are_read() {
        let got = Resolved::parse(
            "host box\nuser nano\nhostname 10.0.0.9\nport 2222\n\
             proxyjump me@first:22,[fd7a::1]:2200,fd7a::2\n",
        )
        .expect("parsed");
        assert_eq!(
            (got.host.as_str(), got.user.as_deref(), got.port),
            ("10.0.0.9", Some("nano"), 2222)
        );
        let jumps: Vec<_> = got
            .jumps
            .iter()
            .map(|j| (j.target.as_str(), j.user.as_deref(), j.port))
            .collect();
        assert_eq!(
            jumps,
            [
                ("first", Some("me"), Some(22)),
                ("fd7a::1", None, Some(2200)),
                ("fd7a::2", None, None)
            ]
        );
    }

    #[test]
    fn none_means_unset() {
        let got =
            Resolved::parse("hostname a\nproxyjump none\nproxycommand none\n").expect("parsed");
        assert_eq!(
            (got.jumps.len(), got.proxy_command, got.port),
            (0, false, 22)
        );
        let got = Resolved::parse("hostname a\nproxycommand nc %h %p\n").expect("parsed");
        assert!(got.proxy_command);
    }

    #[test]
    fn output_without_an_address_or_with_a_bad_port_is_an_error() {
        for bad in [
            "",
            "user me\n",
            "hostname a\nport x\n",
            "hostname a\nproxyjump b:x\n",
        ] {
            assert!(
                matches!(Resolved::parse(bad), Err(Error::Format { .. })),
                "{bad:?}"
            );
        }
        assert!(Resolved::parse("hostname a\nproxyjump -oX\n").is_err());
    }
}
