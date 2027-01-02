//! The machines `tailscale status --json` lists.

use std::net::IpAddr;

use ts_types::{PeerStatus, Status};

use crate::{Error, Target, printable};

/// Another machine of the tailnet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    /// What `ssh` is given: the full DNS name, or an address without one.
    pub target: Target,
    pub ips: Vec<IpAddr>,
    pub os: String,
    pub path: Path,
}

/// How this machine reaches another one over the tailnet right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Path {
    /// Straight to this address.
    Direct(String),
    /// Through the Tailscale relay in this region.
    Relayed(String),
    /// Through another machine of the tailnet that relays.
    PeerRelayed(String),
    /// No recent traffic, so Tailscale has not settled on a path.
    Unknown,
    Offline,
}

impl Machine {
    /// The name without the tailnet's domain; an address stays whole.
    pub fn short(&self) -> &str {
        let name = self.target.as_str();
        if name.parse::<IpAddr>().is_ok() {
            return name;
        }
        name.split('.').next().unwrap_or(name)
    }

    /// Whether `host` is this machine's full DNS name or one of its
    /// addresses. A short name is not enough: it may mean another machine.
    pub fn is(&self, host: &str) -> bool {
        let host = host.strip_suffix('.').unwrap_or(host);
        self.target.as_str().eq_ignore_ascii_case(host)
            || host
                .parse::<IpAddr>()
                .is_ok_and(|ip| self.ips.contains(&ip))
    }
}

/// Reads the JSON, leaving out this machine and any peer with no usable name
/// or address. An error when the form is not the one expected or Tailscale is
/// not connected, so that neither looks like an empty tailnet.
pub fn parse(json: &[u8]) -> Result<Vec<Machine>, Error> {
    let status: Status = serde_json::from_slice(json).map_err(|e| format_error(&e.to_string()))?;
    match status.backend_state.as_str() {
        "Running" => Ok(status
            .sorted_peers()
            .into_iter()
            .filter_map(machine)
            .collect()),
        "" => Err(format_error("no BackendState")),
        state => Err(Error::TailnetDown(printable(state))),
    }
}

fn machine(peer: &PeerStatus) -> Option<Machine> {
    let dns = peer.dns_name.strip_suffix('.').unwrap_or(&peer.dns_name);
    let target = Target::new(dns).ok().or_else(|| {
        let ip = peer.tailscale_ips.first()?;
        Target::new(&ip.to_string()).ok()
    })?;
    Some(Machine {
        target,
        ips: peer.tailscale_ips.clone(),
        os: printable(&peer.os),
        path: path(peer),
    })
}

/// The same order the `tailscale` command uses to describe a peer.
fn path(peer: &PeerStatus) -> Path {
    if !peer.online {
        return Path::Offline;
    }
    if !peer.active {
        return Path::Unknown;
    }
    if !peer.cur_addr.is_empty() {
        return Path::Direct(printable(&peer.cur_addr));
    }
    if !peer.peer_relay.is_empty() {
        return Path::PeerRelayed(printable(&peer.peer_relay));
    }
    if !peer.relay.is_empty() {
        return Path::Relayed(printable(&peer.relay));
    }
    Path::Unknown
}

fn format_error(why: &str) -> Error {
    Error::Format {
        command: "tailscale status --json".to_owned(),
        why: why.to_owned(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn peer(name: &str, ip: &str, path: Path) -> Machine {
        Machine {
            target: Target::new(name).expect("name"),
            ips: vec![ip.parse().expect("ip")],
            os: "linux".into(),
            path,
        }
    }

    /// A status with one peer, whose fields are `peer`.
    fn one(peer: &str) -> String {
        let key = format!("nodekey:{}", "ab".repeat(32));
        format!(r#"{{"BackendState":"Running","Peer":{{"{key}":{{{peer}}}}}}}"#)
    }

    #[test]
    fn the_real_daemons_json_is_read() {
        let json = include_bytes!("../../ts-types/tests/fixtures/status.json");
        let machines = parse(json).expect("parsed");
        assert!(!machines.is_empty());
        assert!(
            machines
                .iter()
                .all(|m| !m.target.as_str().ends_with('.') && !m.ips.is_empty())
        );
    }

    #[test]
    fn the_path_follows_what_tailscale_reports() {
        for (fields, want) in [
            (
                r#""Online":false,"Active":true,"CurAddr":"1.2.3.4:5""#,
                Path::Offline,
            ),
            (r#""Online":true,"Relay":"nyc""#, Path::Unknown),
            (
                r#""Online":true,"Active":true,"Relay":"nyc""#,
                Path::Relayed("nyc".into()),
            ),
            (
                r#""Online":true,"Active":true,"Relay":"nyc","CurAddr":"1.2.3.4:5""#,
                Path::Direct("1.2.3.4:5".into()),
            ),
            (
                r#""Online":true,"Active":true,"Relay":"nyc","PeerRelay":"9.9.9.9:1:vni:2""#,
                Path::PeerRelayed("9.9.9.9:1:vni:2".into()),
            ),
        ] {
            let json = one(&format!(r#""DNSName":"box.tail.ts.net.",{fields}"#));
            assert_eq!(
                parse(json.as_bytes()).expect("parsed")[0].path,
                want,
                "{fields}"
            );
        }
    }

    #[test]
    fn a_name_ssh_could_misread_falls_back_to_the_address() {
        let json = one(r#""DNSName":"-oX","TailscaleIPs":["100.64.0.9"]"#);
        assert_eq!(
            parse(json.as_bytes()).expect("parsed")[0].target.as_str(),
            "100.64.0.9"
        );
        let json = one(r#""DNSName":"-oX""#);
        assert_eq!(parse(json.as_bytes()), Ok(Vec::new()));
    }

    #[test]
    fn broken_json_and_a_stopped_tailscale_are_not_an_empty_list() {
        for bad in ["", "{", "{}", "[]"] {
            assert!(
                matches!(parse(bad.as_bytes()), Err(Error::Format { .. })),
                "{bad:?}"
            );
        }
        assert_eq!(
            parse(br#"{"BackendState":"Stopped"}"#),
            Err(Error::TailnetDown("Stopped".into()))
        );
    }

    #[test]
    fn only_the_full_name_or_an_address_identifies_a_machine() {
        let m = peer("box.tail.ts.net", "100.64.0.9", Path::Unknown);
        assert!(m.is("BOX.tail.ts.net.") && m.is("100.64.0.9"));
        assert!(!m.is("box") && !m.is("100.64.0.90"));
        assert_eq!(m.short(), "box");
        assert_eq!(
            peer("100.64.0.9", "100.64.0.9", Path::Unknown).short(),
            "100.64.0.9"
        );
    }
}
