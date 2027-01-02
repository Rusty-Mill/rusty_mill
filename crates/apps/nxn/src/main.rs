//! `nxn`: your machines, the route to each, and SSH to one.

use std::io::{self, Write};
use std::process::{Command, ExitCode};

use nexus_nodes::{Error, Link, Machine, Node, Path, Route, Target, Tools, merge, node};

const USAGE: &str = "\
Usage: nxn ls             list the machines in your SSH config and tailnet
       nxn route NODE     show the hops to one
       nxn ssh NODE       open SSH to one

NODE is a name `nxn ls` shows, or a tailnet machine's full name or address.
For any other address, use `ssh` itself.

`ls` and `route` log in nowhere, but they evaluate your SSH config with
`ssh -G`, which runs its `Match exec` commands and may look names up in DNS.
`ls` does so for every host in the config.

NXN_SSH and NXN_TAILSCALE name the programs to use instead of those on PATH.
";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    Help,
    List,
    Route(String),
    Ssh(String),
}

fn main() -> ExitCode {
    let args: Option<Vec<String>> = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string().ok())
        .collect();
    let Some(ask) = args.as_deref().and_then(ask) else {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(ask) {
        Ok(code) => code,
        // `nxn ls | head` closes the pipe early; that is not a failure.
        Err(Failed::Output(e)) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(Failed::Output(e)) => fail(&e.to_string()),
        Err(Failed::Node(e)) => fail(&e.to_string()),
    }
}

fn fail(why: &str) -> ExitCode {
    eprintln!("nxn: {why}");
    ExitCode::FAILURE
}

enum Failed {
    Node(Error),
    Output(io::Error),
}

impl From<Error> for Failed {
    fn from(e: Error) -> Self {
        Self::Node(e)
    }
}

impl From<io::Error> for Failed {
    fn from(e: io::Error) -> Self {
        Self::Output(e)
    }
}

fn ask(args: &[String]) -> Option<Ask> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["-h" | "--help" | "help"] => Some(Ask::Help),
        ["ls"] => Some(Ask::List),
        ["route", node] => Some(Ask::Route(node.to_owned())),
        ["ssh", node] => Some(Ask::Ssh(node.to_owned())),
        _ => None,
    }
}

fn run(ask: Ask) -> Result<ExitCode, Failed> {
    let mut out = io::stdout().lock();
    match ask {
        Ask::Help => write!(out, "{USAGE}")?,
        Ask::List => list(&Tools::from_env()?, &mut out)?,
        Ask::Route(name) => {
            let tools = Tools::from_env()?;
            let machines = machines_or_notice(&tools);
            let target = pick(&tools, &name, || machines.clone())?;
            show_route(&tools.route(&target, &machines)?, &mut out)?;
        }
        Ask::Ssh(name) => {
            let tools = Tools::from_env()?;
            let target = pick(&tools, &name, || machines_or_notice(&tools))?;
            return Ok(connect(tools.connect(&target)));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The tailnet's machines; without them the SSH hosts still work, so a
/// failure is told and not fatal.
fn machines_or_notice(tools: &Tools) -> Vec<Machine> {
    tools.machines().unwrap_or_else(|e| {
        eprintln!("nxn: no tailnet machines: {e}");
        Vec::new()
    })
}

fn list(tools: &Tools, out: &mut impl Write) -> Result<(), Failed> {
    let machines = machines_or_notice(tools);
    let nodes = merge(tools.resolve_all(tools.hosts()?), &machines);
    let rows: Vec<[String; 3]> = nodes.iter().map(row).collect();
    write_table(&rows, out)?;
    Ok(())
}

fn row(node: &Node) -> [String; 3] {
    let state = node
        .machine
        .as_ref()
        .map(|m| path(&m.path))
        .unwrap_or_default();
    let (address, note) = match &node.config {
        None => (node.target.to_string(), state),
        Some(Ok(resolved)) => (resolved.host.clone(), state),
        Some(Err(e)) => ("?".to_owned(), e.to_string()),
    };
    [node.name.clone(), address, note]
}

/// Columns two spaces apart, with nothing after the last text of a line.
fn write_table(rows: &[[String; 3]], out: &mut impl Write) -> io::Result<()> {
    let width = |column: usize| {
        rows.iter()
            .map(|r| r[column].chars().count())
            .max()
            .unwrap_or(0)
    };
    let (name, address) = (width(0), width(1));
    for [a, b, c] in rows {
        writeln!(
            out,
            "{}",
            format!("{a:name$}  {b:address$}  {c}").trim_end()
        )?;
    }
    Ok(())
}

fn show_route(route: &Route, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "this machine")?;
    for hop in &route.hops {
        let user = hop
            .user
            .as_ref()
            .map(|u| format!("{u}@"))
            .unwrap_or_default();
        let host = if hop.host.contains(':') {
            format!("[{}]", hop.host)
        } else {
            hop.host.clone()
        };
        writeln!(
            out,
            "  -> {}  {user}{host}:{}  {}",
            hop.name,
            hop.port,
            link(&hop.link)
        )?;
    }
    Ok(())
}

fn link(link: &Link) -> String {
    match link {
        Link::Tailnet(p) => format!("tailnet, {}", path(p)),
        Link::Network => "network".to_owned(),
        Link::Jump => "through the hop before; its path can't be seen from here".to_owned(),
        Link::ProxyCommand => "through a ProxyCommand; its path can't be seen".to_owned(),
    }
}

fn path(path: &Path) -> String {
    match path {
        Path::Direct(address) => format!("direct {address}"),
        Path::Relayed(region) => format!("relayed ({region})"),
        Path::PeerRelayed(relay) => format!("relayed by a peer ({relay})"),
        Path::Unknown => "idle, path unknown".to_owned(),
        Path::Offline => "offline".to_owned(),
    }
}

/// What to give `ssh` for the node a person typed. An SSH config host wins
/// and needs no Tailscale; else it must be a tailnet machine. A name that is
/// neither is refused, so one that was listed and has gone since never turns
/// into an address of its own.
fn pick(
    tools: &Tools,
    name: &str,
    machines: impl FnOnce() -> Vec<Machine>,
) -> Result<Target, Error> {
    let target = Target::new(name)?;
    let hosts = tools.hosts()?;
    if hosts.contains(&target) {
        return Ok(target);
    }
    node::named(&hosts, &machines(), name)
}

/// Hands the terminal to `ssh`, and its exit code back.
#[cfg(unix)]
fn connect(mut ssh: Command) -> ExitCode {
    use std::os::unix::process::CommandExt;
    // `exec` only returns when it failed.
    let why = ssh.exec();
    fail(&format!("{}: {why}", ssh.get_program().display()))
}

#[cfg(not(unix))]
fn connect(mut ssh: Command) -> ExitCode {
    match ssh.status() {
        Ok(status) => {
            // `ssh` uses 0 to 255; anything else, such as a Windows crash
            // code, is a plain failure.
            let code = status.code().and_then(|c| u8::try_from(c).ok());
            code.map_or(ExitCode::FAILURE, ExitCode::from)
        }
        Err(e) => fail(&format!("{}: {e}", ssh.get_program().display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(line: &str) -> Option<Ask> {
        ask(&line
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>())
    }

    #[test]
    fn the_command_line_is_read() {
        assert_eq!(asked("ls"), Some(Ask::List));
        assert_eq!(asked("route box"), Some(Ask::Route("box".into())));
        assert_eq!(asked("ssh box"), Some(Ask::Ssh("box".into())));
        for bad in ["", "ssh", "ls all", "ssh box uptime", "nope"] {
            assert_eq!(asked(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn columns_line_up_without_trailing_spaces() {
        let rows = [["a", "10.0.0.1", ""], ["long", "b", "offline"]].map(|r| r.map(String::from));
        let mut out = Vec::new();
        write_table(&rows, &mut out).expect("written");
        assert_eq!(
            String::from_utf8_lossy(&out),
            "a     10.0.0.1\nlong  b         offline\n"
        );
    }
}
