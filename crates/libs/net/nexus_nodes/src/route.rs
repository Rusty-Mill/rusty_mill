//! The hops between this machine and a target, for the wiring view.

use std::collections::HashSet;

use crate::node::find;
use crate::{Error, Machine, Path, Resolved, Target};

/// The hops in the order a connection passes them; the last is the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub hops: Vec<Hop>,
}

/// One machine on the way, and how it is reached from the one before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hop {
    /// The name `ssh` was given.
    pub name: String,
    pub host: String,
    pub user: Option<String>,
    pub port: u16,
    pub link: Link,
}

/// How a hop is reached from the one before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// Over the tailnet, from this machine.
    Tailnet(Path),
    /// At an address that is not a tailnet machine's.
    Network,
    /// Through the SSH connection to the hop before. The path behind it
    /// belongs to that machine and can't be seen from here.
    Jump,
    /// Through a `ProxyCommand`, whose path can't be told.
    ProxyCommand,
}

/// A hop before its link is known.
struct Stop {
    target: Target,
    resolved: Resolved,
}

impl Route {
    /// Works out the route to `target`, asking `resolve` what the SSH config
    /// makes of each name on the way.
    pub fn to(
        target: &Target,
        machines: &[Machine],
        mut resolve: impl FnMut(&Target) -> Result<Resolved, Error>,
    ) -> Result<Self, Error> {
        let mut stops = vec![stop(target.clone(), &mut resolve)?];
        let mut expanded = HashSet::new();
        // `ssh` reaches the first jump with that host's own config, so its
        // jumps come before it. It reaches the later ones through the jump
        // before, whatever their config says.
        while let Some(first) = stops.first()
            && !first.resolved.jumps.is_empty()
        {
            if !expanded.insert(first.target.clone()) {
                return Err(Error::JumpLoop(target.to_string()));
            }
            let jumps = first.resolved.jumps.clone();
            let mut before = Vec::with_capacity(jumps.len());
            for jump in jumps {
                let mut next = stop(jump.target, &mut resolve)?;
                next.resolved.user = jump.user.or(next.resolved.user);
                next.resolved.port = jump.port.unwrap_or(next.resolved.port);
                before.push(next);
            }
            stops.splice(0..0, before);
        }
        let hops = stops
            .into_iter()
            .enumerate()
            .map(|(at, stop)| hop(stop, at == 0, machines));
        Ok(Self {
            hops: hops.collect(),
        })
    }
}

fn stop(
    target: Target,
    resolve: &mut impl FnMut(&Target) -> Result<Resolved, Error>,
) -> Result<Stop, Error> {
    let resolved = resolve(&target)?;
    Ok(Stop { target, resolved })
}

fn hop(Stop { target, resolved }: Stop, first: bool, machines: &[Machine]) -> Hop {
    let link = match find(machines, &resolved.host) {
        _ if !first => Link::Jump,
        _ if resolved.proxy_command => Link::ProxyCommand,
        Some(machine) => Link::Tailnet(machine.path.clone()),
        None => Link::Network,
    };
    Hop {
        name: target.to_string(),
        host: resolved.host,
        user: resolved.user,
        port: resolved.port,
        link,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tailnet::tests::peer;

    /// The route to `to` where `config` gives each name's `ssh -G` output.
    fn route(
        to: &str,
        config: &[(&str, &str)],
        machines: &[Machine],
    ) -> Result<Vec<(String, Link)>, Error> {
        let target = Target::new(to).expect("name");
        let route = Route::to(&target, machines, |name| {
            let (_, text) = config
                .iter()
                .find(|(n, _)| *n == name.as_str())
                .ok_or_else(|| Error::Tool(format!("no {name}")))?;
            Resolved::parse(text)
        })?;
        Ok(route.hops.into_iter().map(|h| (h.name, h.link)).collect())
    }

    #[test]
    fn a_direct_host_is_one_hop() {
        let got = route("web", &[("web", "hostname example.com\n")], &[]);
        assert_eq!(got, Ok(vec![("web".into(), Link::Network)]));
    }

    #[test]
    fn a_tailnet_host_shows_its_path() {
        let relayed = Path::Relayed("nyc".into());
        let machines = [peer("box.t.ts.net", "100.64.0.1", relayed.clone())];
        let got = route("box", &[("box", "hostname 100.64.0.1\n")], &machines);
        assert_eq!(got, Ok(vec![("box".into(), Link::Tailnet(relayed))]));
    }

    #[test]
    fn only_the_first_hop_shows_a_path_seen_from_here() {
        let machines = [
            peer(
                "bastion.t.ts.net",
                "100.64.0.1",
                Path::Direct("1.2.3.4:5".into()),
            ),
            peer("db.t.ts.net", "100.64.0.2", Path::Offline),
        ];
        let config = [
            ("db", "hostname 100.64.0.2\nproxyjump bastion\n"),
            ("bastion", "hostname 100.64.0.1\n"),
        ];
        let want = vec![
            (
                "bastion".into(),
                Link::Tailnet(Path::Direct("1.2.3.4:5".into())),
            ),
            ("db".into(), Link::Jump),
        ];
        assert_eq!(route("db", &config, &machines), Ok(want));
    }

    #[test]
    fn the_first_jumps_own_jumps_come_first_and_a_later_ones_do_not_count() {
        let config = [
            ("db", "hostname db\nproxyjump a,b\n"),
            ("a", "hostname a\nproxyjump outer\n"),
            ("b", "hostname b\nproxyjump ignored\n"),
            ("outer", "hostname outer\nproxycommand nc %h %p\n"),
        ];
        let names: Vec<_> = route("db", &config, &[]).expect("route");
        let names: Vec<_> = names.iter().map(|(n, l)| (n.as_str(), l)).collect();
        assert_eq!(
            names,
            [
                ("outer", &Link::ProxyCommand),
                ("a", &Link::Jump),
                ("b", &Link::Jump),
                ("db", &Link::Jump)
            ]
        );
    }

    #[test]
    fn a_jump_overrides_the_user_and_port_of_its_config() {
        let config = [
            ("db", "hostname db\nproxyjump me@a:2200\n"),
            ("a", "hostname a\nuser other\nport 22\n"),
        ];
        let target = Target::new("db").expect("name");
        let route = Route::to(&target, &[], |name| {
            Resolved::parse(
                config
                    .iter()
                    .find(|(n, _)| *n == name.as_str())
                    .expect("known")
                    .1,
            )
        })
        .expect("route");
        assert_eq!(
            (route.hops[0].user.as_deref(), route.hops[0].port),
            (Some("me"), 2200)
        );
    }

    #[test]
    fn a_jump_loop_and_an_unresolved_jump_are_errors() {
        let config = [
            ("a", "hostname a\nproxyjump b\n"),
            ("b", "hostname b\nproxyjump a\n"),
        ];
        assert_eq!(route("a", &config, &[]), Err(Error::JumpLoop("a".into())));
        let config = [("a", "hostname a\nproxyjump gone\n")];
        assert_eq!(route("a", &config, &[]), Err(Error::Tool("no gone".into())));
    }
}
