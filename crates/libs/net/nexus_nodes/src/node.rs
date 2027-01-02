//! One list out of two: SSH config hosts and tailnet machines.

use std::collections::{HashMap, HashSet};

use crate::{Error, Machine, Resolved, Target, printable};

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
    let hosts: Vec<Target> = nodes.iter().map(|n| n.target.clone()).collect();
    for entry in entries(&hosts, machines) {
        if nodes
            .iter()
            .any(|n| n.machine.as_ref() == Some(entry.machine))
        {
            continue;
        }
        nodes.push(Node {
            name: entry.name,
            target: entry.target,
            config: None,
            machine: Some(entry.machine.clone()),
        });
    }
    nodes
}

/// A tailnet machine with the name that picks it and no other.
struct Entry<'a> {
    name: String,
    target: Target,
    machine: &'a Machine,
}

/// Names every machine, whether or not a host stands for it, so that a name
/// means the same here and in [`named`], in whatever order the machines come.
/// `ssh` is given the full name if only this machine has it and no SSH host
/// does, else the first address of which that is true. A machine with neither
/// can't be told apart, so it gets no entry. A short name is shown only when
/// nothing else has it.
fn entries<'a>(hosts: &[Target], machines: &'a [Machine]) -> Vec<Entry<'a>> {
    let mut taken: HashSet<String> = hosts.iter().map(|h| lower(h.as_str())).collect();
    let mut shorts: HashMap<String, usize> = HashMap::new();
    for machine in machines {
        *shorts.entry(lower(machine.short())).or_default() += 1;
    }
    let mut entries = Vec::with_capacity(machines.len());
    for machine in machines {
        let addresses = machine
            .ips
            .iter()
            .filter_map(|ip| Target::new(&ip.to_string()).ok());
        let target = std::iter::once(machine.target.clone())
            .chain(addresses)
            .find(|t| !taken.contains(&lower(t.as_str())) && count(machines, t.as_str()) == 1);
        let Some(target) = target else {
            continue;
        };
        let short = lower(machine.short());
        let alone = shorts.get(&short) == Some(&1) && !taken.contains(&short);
        let name = if alone {
            machine.short()
        } else {
            target.as_str()
        };
        taken.insert(lower(name));
        entries.push(Entry {
            name: name.to_owned(),
            target,
            machine,
        });
    }
    entries
}

fn lower(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// How many machines have `host` as their full name or an address.
fn count(machines: &[Machine], host: &str) -> usize {
    machines.iter().filter(|m| m.is(host)).count()
}

/// What to give `ssh` for the tailnet machine [`merge`] shows as `name`, or
/// that alone has it as its full name or address. An error if several have it
/// or none does: a machine that has left the tailnet since it was listed must
/// not turn into whatever `ssh` makes of its name.
pub fn named(hosts: &[Target], machines: &[Machine], name: &str) -> Result<Target, Error> {
    let shown = |e: &Entry<'_>| e.name.eq_ignore_ascii_case(name);
    if let Some(entry) = entries(hosts, machines).into_iter().find(shown) {
        return Ok(entry.target);
    }
    // An address is used as it was typed: the config may treat the machine's
    // other names differently.
    if find(machines, name).is_some() {
        return Target::new(name);
    }
    let called = |m: &&Machine| m.is(name) || m.short().eq_ignore_ascii_case(name);
    match machines.iter().filter(called).count() {
        0 => Err(Error::Unknown(printable(name))),
        _ => Err(Error::Ambiguous(printable(name))),
    }
}

/// The one machine whose full name or address is `host`; none if several
/// have it, since nothing says which of them `ssh` would reach.
pub(crate) fn find<'a>(machines: &'a [Machine], host: &str) -> Option<&'a Machine> {
    let mut found = machines.iter().filter(|m| m.is(host));
    found.next().filter(|_| found.next().is_none())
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

    /// Every name the list shows, given back, must lead to the same target.
    fn assert_round_trip(aliases: &[(&str, &str)], machines: &[Machine]) -> Vec<(String, String)> {
        let hosts: Vec<_> = aliases.iter().map(|(name, to)| host(name, to)).collect();
        let targets: Vec<Target> = hosts.iter().map(|(t, _)| t.clone()).collect();
        let nodes = merge(hosts, machines);
        for (at, node) in nodes.iter().enumerate() {
            assert!(
                nodes[..at].iter().all(|n| n.name != node.name),
                "{} twice",
                node.name
            );
            if node.config.is_none() {
                assert!(!targets.contains(&node.target), "{} is a host", node.name);
                assert_eq!(
                    named(&targets, machines, &node.name),
                    Ok(node.target.clone())
                );
            }
        }
        let shown = nodes.into_iter().map(|n| (n.name, n.target.to_string()));
        shown.collect()
    }

    #[test]
    fn every_shown_name_is_unique_and_leads_back_to_its_target() {
        let box1 = peer("box.t.ts.net", "100.64.0.1", Path::Unknown);
        let box2 = peer("BOX.other.ts.net", "100.64.0.2", Path::Unknown);
        let pair = |name: &str, target: &str| (name.to_owned(), target.to_owned());

        // Hosts that have a machine's short and full name but lead elsewhere.
        let shown = assert_round_trip(
            &[("box", "10.0.0.1"), ("box.t.ts.net", "10.0.0.1")],
            std::slice::from_ref(&box1),
        );
        assert_eq!(shown[2], pair("100.64.0.1", "100.64.0.1"));
        // The same where only the case differs.
        let shown = assert_round_trip(&[("Box.T.ts.net", "10.0.0.1")], std::slice::from_ref(&box1));
        assert_eq!(shown[1], pair("box", "100.64.0.1"));
        // All its names are hosts: those are what the list shows.
        let all = [("box.t.ts.net", "10.0.0.1"), ("100.64.0.1", "10.0.0.1")];
        assert_eq!(
            assert_round_trip(&all, std::slice::from_ref(&box1)).len(),
            2
        );
        // One short name, two machines, one of them behind a host.
        let both = [box1, box2];
        let shown = assert_round_trip(&[("work", "100.64.0.1")], &both);
        assert_eq!(shown[1], pair("BOX.other.ts.net", "BOX.other.ts.net"));
    }

    #[test]
    fn a_short_name_of_two_machines_is_refused_and_an_unknown_one_is_not_ours() {
        let one = peer("box.t.ts.net", "100.64.0.1", Path::Unknown);
        let two = peer("box.other.ts.net", "100.64.0.2", Path::Unknown);
        let target = |t: &str| Ok(Target::new(t).expect("name"));
        // A machine that joins the tailnet later can't take over the name.
        assert_eq!(
            named(&[], std::slice::from_ref(&one), "BOX"),
            target("box.t.ts.net")
        );
        let both = [two, one];
        assert_eq!(
            named(&[], &both, "box"),
            Err(Error::Ambiguous("box".into()))
        );
        assert_eq!(named(&[], &both, "box.t.ts.net."), target("box.t.ts.net."));
        assert_eq!(named(&[], &both, "100.64.0.2"), target("100.64.0.2"));
        assert_eq!(named(&[], &both, "web"), Err(Error::Unknown("web".into())));
    }

    #[test]
    fn machines_with_one_full_name_are_told_apart_by_address_only() {
        let one = peer("box.t.ts.net", "100.64.0.1", Path::Unknown);
        let two = peer("box.t.ts.net", "100.64.0.2", Path::Unknown);
        for both in [[one.clone(), two.clone()], [two.clone(), one.clone()]] {
            for (name, target) in assert_round_trip(&[], &both) {
                assert_eq!(name, target);
                assert!(name.starts_with("100.64.0."), "{name}");
            }
            for name in ["box", "box.t.ts.net"] {
                assert_eq!(named(&[], &both, name), Err(Error::Ambiguous(name.into())));
            }
            // A host that goes to the shared name belongs to neither.
            let nodes = merge(vec![host("work", "box.t.ts.net")], &both);
            assert!(nodes[0].machine.is_none() && nodes.len() == 3);
        }

        // Nothing tells these apart, so neither can be chosen.
        let same = [one.clone(), one];
        assert_eq!(merge(Vec::new(), &same), Vec::new());
        assert_eq!(
            named(&[], &same, "100.64.0.1"),
            Err(Error::Ambiguous("100.64.0.1".into()))
        );
    }

    #[test]
    fn a_name_keeps_its_machine_or_stops_working_when_the_tailnet_changes() {
        let one = peer("box.t.ts.net", "100.64.0.1", Path::Unknown);
        let two = peer("pi.t.ts.net", "100.64.0.2", Path::Unknown);
        let before = assert_round_trip(&[], &[one.clone(), two.clone()]);
        let mut after = assert_round_trip(&[], &[two.clone(), one]);
        after.reverse();
        assert_eq!(before, after);
        for name in ["box", "box.t.ts.net", "100.64.0.1"] {
            let gone = named(&[], std::slice::from_ref(&two), name);
            assert_eq!(gone, Err(Error::Unknown(name.into())));
        }
    }

    #[test]
    fn a_host_ssh_cannot_resolve_is_still_listed() {
        let failed = Err(Error::Tool("ssh -G took too long".into()));
        let nodes = merge(vec![(Target::new("slow").expect("name"), failed)], &[]);
        assert!(matches!(&nodes[0].config, Some(Err(Error::Tool(_)))));
    }
}
