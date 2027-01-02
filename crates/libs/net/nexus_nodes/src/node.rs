//! One list out of two: SSH config hosts and tailnet machines.

use std::collections::HashSet;

use crate::{Error, Machine, Resolved, Target};

/// A machine you can open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// What the list shows and a person types; unique in the list.
    pub name: String,
    /// What `ssh` is given.
    pub target: Target,
    /// What the SSH config makes of it, or why that can't be told; `None` for
    /// a machine the config does not name.
    pub config: Option<Result<Resolved, Error>>,
    /// The tailnet machine it is, when its address says so.
    pub machine: Option<Machine>,
}

/// The SSH hosts in config order, each joined with the tailnet machine it
/// connects to, then the tailnet machines no host stands for. Two hosts for
/// one machine stay two nodes, since their users or ports may differ.
pub fn merge(hosts: Vec<(Target, Result<Resolved, Error>)>, machines: &[Machine]) -> Vec<Node> {
    let mut nodes: Vec<Node> = hosts
        .into_iter()
        .map(|(target, resolved)| Node {
            name: target.to_string(),
            machine: resolved
                .as_ref()
                .ok()
                .and_then(|r| find(machines, &r.host))
                .cloned(),
            config: Some(resolved),
            target,
        })
        .collect();
    let mut taken: HashSet<String> = nodes.iter().map(|n| n.name.to_ascii_lowercase()).collect();
    for machine in machines {
        if nodes.iter().any(|n| n.machine.as_ref() == Some(machine)) {
            continue;
        }
        let short = machine.short();
        let name = if taken.insert(short.to_ascii_lowercase()) {
            short
        } else {
            machine.target.as_str()
        };
        nodes.push(Node {
            name: name.to_owned(),
            target: machine.target.clone(),
            config: None,
            machine: Some(machine.clone()),
        });
    }
    nodes
}

/// The tailnet machine the list shows as `name`, or whose full name or
/// address it is, as what `ssh` is given. A short name that an SSH host or an
/// earlier machine has is not this machine's, just as in [`merge`].
pub fn named(hosts: &[Target], machines: &[Machine], name: &str) -> Option<Target> {
    let short = || {
        let is = |other: &str| other.eq_ignore_ascii_case(name);
        machines
            .iter()
            .find(|m| is(m.short()))
            .filter(|_| !hosts.iter().any(|h| is(h.as_str())))
    };
    find(machines, name)
        .or_else(short)
        .map(|m| m.target.clone())
}

/// The machine whose full name or address is `host`.
pub(crate) fn find<'a>(machines: &'a [Machine], host: &str) -> Option<&'a Machine> {
    machines.iter().find(|m| m.is(host))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Path;
    use crate::tailnet::tests::peer;

    fn host(name: &str, address: &str) -> (Target, Result<Resolved, Error>) {
        let resolved = Resolved::parse(&format!("hostname {address}\n"));
        (Target::new(name).expect("name"), resolved)
    }

    fn names(nodes: &[Node]) -> Vec<&str> {
        nodes.iter().map(|n| n.name.as_str()).collect()
    }

    #[test]
    fn a_host_and_its_machine_are_one_node() {
        let machines = [
            peer("box.t.ts.net", "100.64.0.1", Path::Unknown),
            peer("pi.t.ts.net", "100.64.0.2", Path::Unknown),
        ];
        let nodes = merge(
            vec![
                host("work", "box.t.ts.net"),
                host("root", "100.64.0.1"),
                host("web", "example.com"),
            ],
            &machines,
        );
        assert_eq!(names(&nodes), ["work", "root", "web", "pi"]);
        let joined: Vec<bool> = nodes.iter().map(|n| n.machine.is_some()).collect();
        assert_eq!(joined, [true, true, false, true]);
        assert_eq!(nodes[3].target.as_str(), "pi.t.ts.net");
    }

    #[test]
    fn a_shared_name_without_a_shared_address_stays_two_nodes() {
        let machines = [peer("box.t.ts.net", "100.64.0.1", Path::Unknown)];
        let nodes = merge(vec![host("Box", "192.168.1.5")], &machines);
        assert_eq!(names(&nodes), ["Box", "box.t.ts.net"]);
        assert!(nodes[0].machine.is_none());
    }

    #[test]
    fn a_machine_is_found_by_the_name_the_list_shows() {
        let machines = [
            peer("box.t.ts.net", "100.64.0.1", Path::Unknown),
            peer("box.other.ts.net", "100.64.0.2", Path::Unknown),
        ];
        assert_eq!(
            names(&merge(Vec::new(), &machines)),
            ["box", "box.other.ts.net"]
        );
        let found =
            |hosts: &[Target], name: &str| named(hosts, &machines, name).map(|t| t.to_string());
        assert_eq!(found(&[], "BOX"), Some("box.t.ts.net".into()));
        assert_eq!(
            found(&[], "box.other.ts.net"),
            Some("box.other.ts.net".into())
        );
        assert_eq!(found(&[], "100.64.0.2"), Some("box.other.ts.net".into()));
        assert_eq!(found(&[Target::new("box").expect("name")], "box"), None);
        assert_eq!(found(&[], "web"), None);
    }

    #[test]
    fn a_host_ssh_cannot_resolve_is_still_listed() {
        let failed = Err(Error::Tool("ssh -G took too long".into()));
        let nodes = merge(vec![(Target::new("slow").expect("name"), failed)], &[]);
        assert!(matches!(&nodes[0].config, Some(Err(Error::Tool(_)))));
    }
}
