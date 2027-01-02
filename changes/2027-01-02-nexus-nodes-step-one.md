---
category: Added
changelog: The nexus_nodes library and the nxn command list the machines in your SSH config and tailnet, show the route to one and open SSH to it
---

## 2027-01-02 - Nexus Nodes step one: one list of machines, and the route to each

- **Added:** `nexus_nodes` (library) reads the hosts your SSH config names, asks the installed `ssh -G` what each stands for and `tailscale status --json` for the tailnet, and merges them into one list. It speaks no protocol itself and adds no third-party dependency.
- **Added:** `nxn` (command): `nxn ls`, `nxn route NODE` and `nxn ssh NODE`.
- **Added:** `nexus_nodes` at Normal priority in the Millwright priorities (D1306). The Wheelhouse tab (D1305) is step two.
- **Note:** `nxn ls` and `nxn route` log in nowhere, but `ssh -G` runs the SSH config's `Match exec` commands and may look names up in DNS. The usage text says so.
- **Known limitations:** a name that two tailnet machines share is refused, and they are listed by what tells them apart; `nxn route` and `nxn ssh` take only machines from the list, and `ssh` itself serves any other address; names in the system-wide SSH config are not listed. An SSH host is joined to a tailnet machine only by full DNS name or address, so a host that relies on a MagicDNS short name shows as its own entry. Only the first hop's direct or relayed state can be seen from this machine. A machine name that starts with `-` or has a space is refused.
