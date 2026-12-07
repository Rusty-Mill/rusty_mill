//! Finding a saved or declared host's socket (C35, C49): the hosts file and
//! the config's `hosts`, then each address in order: a local socket, an
//! OpenSSH forward ([`crate::ssh`]) or a pinned TLS relay ([`crate::tls`]).
//! Shared by `rusty-mux-ctl --host` and the GUI's host hub (C58), so both
//! reach a host the same way.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusty_mux_script::Problem;
use rusty_mux_script::hosts::{self, Address, Declared, Host};

use crate::stop::Stop;

/// The files a host is looked up in, and the `ssh` that ssh addresses run.
#[derive(Clone, Copy, Default)]
pub struct Files<'a> {
    /// The saved hosts, `rusty_mux/hosts.json` in the config directory.
    pub hosts: Option<&'a Path>,
    /// The config that declares hosts and a home.
    pub config: Option<&'a Path>,
    /// `$RUSTY_MUX_SSH`; `ssh` when unset.
    pub ssh: Option<&'a OsStr>,
}

/// What kind of failure a host lookup was; `rusty-mux-ctl` maps it to an
/// exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// An unknown host, or no hosts file to look in.
    Usage,
    /// A bad file, or a pinned certificate that changed.
    Failed,
    /// No address answered.
    Unreachable,
}

/// A refused lookup: its kind, and why, in words for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub kind: Kind,
    pub reason: String,
}

impl Refused {
    fn new(kind: Kind, reason: impl Into<String>) -> Self {
        Self {
            kind,
            reason: reason.into(),
        }
    }
}

/// How long `--host` waits for one socket address to connect.
pub const SOCKET_PATIENCE: Duration = Duration::from_secs(2);

/// How long `--host` waits for one ssh address's forward to come up: a
/// login with a key or an agent, never a prompt (term pack D178).
#[cfg_attr(not(unix), allow(dead_code))]
pub const SSH_PATIENCE: Duration = Duration::from_secs(10);

/// Why an `ssh` address is skipped where ctl cannot reach one.
#[cfg_attr(unix, allow(dead_code))]
const NO_SSH: &str = "ssh addresses need Unix";

/// The address of a host that answered: the socket to use and, for an ssh
/// address, the forward that reaches it, which must live while the socket
/// is used. Dropping it stops the forward.
pub struct Reached {
    pub socket: PathBuf,
    #[cfg(unix)]
    _forward: Option<crate::ssh::Forward>,
    #[cfg(unix)]
    _relay: Option<crate::tls::Relay>,
}

impl Reached {
    /// A socket on this machine.
    pub fn local(socket: PathBuf) -> Self {
        Self {
            socket,
            #[cfg(unix)]
            _forward: None,
            #[cfg(unix)]
            _relay: None,
        }
    }
}

/// The overlay file beside the config file `config` (C59).
pub fn overlay_path(config: Option<&Path>) -> Option<PathBuf> {
    rusty_mux_script::overlay::path(|name| std::env::var_os(name), config)
}

/// The text of `path`; empty when it is not there.
pub fn read_or_empty(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// The overlay's text for the config at `config`; empty when there is none.
pub fn read_overlay(config: Option<&Path>) -> Result<String, String> {
    overlay_path(config).map_or(Ok(String::new()), |p| read_or_empty(&p))
}

/// The hosts file, as [`hosts::hosts_path`] finds it.
pub fn default_path() -> Option<PathBuf> {
    hosts::hosts_path(|name| std::env::var_os(name))
}

/// The config file, as [`rusty_mux_script::default_path`] finds it.
pub fn default_config() -> Option<PathBuf> {
    rusty_mux_script::default_path(|name| std::env::var_os(name))
}

/// The hosts at `path`; none when the file does not exist. The error names
/// the file and lists every problem, one per line.
pub fn load(path: &Path) -> Result<Vec<Host>, String> {
    match read(path)? {
        None => Ok(Vec::new()),
        Some(text) => hosts::parse_hosts(&text).map_err(|p| named(path, &p)),
    }
}

/// The hosts the config at `path` and its overlay declare; none without either.
/// Only `hosts` and `home` are checked, so an unrelated typo in the config
/// never stops `--host`.
pub fn load_declared(path: Option<&Path>) -> Result<Declared, String> {
    let Some(path) = path else {
        return Ok(Declared::default());
    };
    let file = read(path)?;
    let overlay = read_overlay(Some(path))?;
    if file.is_none() && overlay.trim().is_empty() {
        return Ok(Declared::default());
    }
    // The client settings overlay (C59) is laid over the file first.
    let text = rusty_mux_script::overlay::merge(&file.unwrap_or_default(), &overlay)?;
    rusty_mux_script::parse_declared(&text).map_err(|p| named(path, &p))
}

/// The text at `path`; `None` when there is no file.
fn read(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Every problem, one per line, each naming the file.
fn named(path: &Path, problems: &[Problem]) -> String {
    let lines: Vec<String> = problems
        .iter()
        .map(|p| format!("{}: {p}", path.display()))
        .collect();
    lines.join("\n")
}

/// Every host ctl knows: the config's, then the hosts file's.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Known {
    pub declared: Declared,
    pub saved: Vec<Host>,
}

impl Known {
    /// The hosts of the files at `hosts` and `config`; a missing file has
    /// none.
    pub fn load(hosts: Option<&Path>, config: Option<&Path>) -> Result<Self, String> {
        let declared = load_declared(config)?;
        let saved = match hosts {
            Some(path) => load(path)?,
            None => Vec::new(),
        };
        Ok(Self { declared, saved })
    }

    /// Every host name once, declared ones first (a declared host shadows
    /// a saved one of its name).
    pub fn names(&self) -> Vec<&str> {
        let declared = self.declared.hosts.iter().map(|h| h.name.as_str());
        let saved = self
            .saved
            .iter()
            .filter(|h| self.declared.host(&h.name).is_none())
            .map(|h| h.name.as_str());
        let mut names: Vec<&str> = declared.chain(saved).collect();
        names.dedup();
        names
    }

    /// The host `--host name` uses: the declared one, else the saved one.
    pub fn find(&self, name: &str) -> Option<&Host> {
        self.declared
            .host(name)
            .or_else(|| self.saved.iter().find(|h| h.name == name))
    }
}

/// The socket of the first of host `name`'s addresses that connects, each
/// given [`SOCKET_PATIENCE`] within `stop`. An unknown host is a usage
/// error, a bad hosts file a failure, and no address connecting leaves the
/// host unreachable, with each address's reason.
#[cfg(any(unix, windows))]
pub fn resolve(name: &str, files: &Files<'_>, stop: &Stop) -> Result<Reached, Refused> {
    let shown: Vec<String> = [files.config, files.hosts]
        .into_iter()
        .flatten()
        .map(|p| p.display().to_string())
        .collect();
    if shown.is_empty() {
        return Err(Refused::new(
            Kind::Usage,
            "--host needs a hosts file: set XDG_CONFIG_HOME or HOME",
        ));
    }
    let known =
        Known::load(files.hosts, files.config).map_err(|e| Refused::new(Kind::Failed, e))?;
    let host = known.find(name).ok_or_else(|| {
        Refused::new(
            Kind::Usage,
            format!("no host `{name}` in {}", shown.join(" or ")),
        )
    })?;
    let mut reasons = Vec::new();
    for address in &host.addresses {
        // Out of time: the rest are not tried (a TLS probe cannot be cut short).
        if let Err(e) = stop.check() {
            reasons.push(format!("  {}: {e}", address.describe()));
            continue;
        }
        match reach(name, address, files, stop) {
            Ok(reached) => return Ok(reached),
            // A changed certificate is no reason to try the next address:
            // that would hide an interception behind a working fallback.
            Err(Refusal::Pinned(why)) => {
                return Err(Refused::new(Kind::Failed, format!("host `{name}`: {why}")));
            }
            Err(Refusal::Other(reason)) => {
                reasons.push(format!("  {}: {reason}", address.describe()));
            }
        }
    }
    Err(Refused::new(
        Kind::Unreachable,
        format!("host `{name}`: no address answered\n{}", reasons.join("\n")),
    ))
}

#[cfg(not(any(unix, windows)))]
pub fn resolve(_: &str, _: &Files<'_>, _: &Stop) -> Result<Reached, Refused> {
    Err(Refused::new(Kind::Unreachable, "needs Unix sockets"))
}

/// The socket `address` reaches: a local one once a connection to it
/// succeeds, an ssh one once its forward is up.
#[cfg(any(unix, windows))]
fn reach(
    name: &str,
    address: &Address,
    files: &Files<'_>,
    stop: &Stop,
) -> Result<Reached, Refusal> {
    match address {
        Address::Tls { addr, pin } => relay(name, addr, pin, files),
        Address::Socket { socket } => Ok(probe(PathBuf::from(socket), stop).map(Reached::local)?),
        Address::Ssh { dest, socket, .. } => Ok(forward(dest, Path::new(socket), files, stop)?),
    }
}

/// Why an address was not reached.
#[cfg(any(unix, windows))]
enum Refusal {
    /// The server's certificate is not the pinned one: no other address.
    #[cfg_attr(not(unix), allow(dead_code))] // only the Unix relay pins
    Pinned(String),
    /// Not reachable: the next address may be.
    Other(String),
}

#[cfg(any(unix, windows))]
impl From<&str> for Refusal {
    fn from(why: &str) -> Self {
        Self::Other(why.to_owned())
    }
}

#[cfg(any(unix, windows))]
impl From<String> for Refusal {
    fn from(why: String) -> Self {
        Self::Other(why)
    }
}

/// `socket`, once a connection to it succeeds within [`SOCKET_PATIENCE`].
#[cfg(any(unix, windows))]
fn probe(socket: PathBuf, stop: &Stop) -> Result<PathBuf, String> {
    let within = stop.sooner(Instant::now() + SOCKET_PATIENCE);
    match crate::dial::connect(&socket, &within) {
        Ok(_probe) => Ok(socket),
        Err(e) if e.kind() == io::ErrorKind::TimedOut => Err("no answer within 2 s".into()),
        Err(e) => Err(crate::dial::unreachable(&socket, &e)),
    }
}

/// `remote` on `dest`, through an OpenSSH forward (`$RUSTY_MUX_SSH`, else
/// `ssh`) that logs in without asking, once it is up within
/// [`SSH_PATIENCE`] and `stop`'s deadline. The connection itself is not
/// probed: the first one through the forward is the call's.
#[cfg(unix)]
fn forward(dest: &str, remote: &Path, files: &Files<'_>, stop: &Stop) -> Result<Reached, String> {
    use crate::ssh::{Forward, Login};

    let program = files.ssh.map_or_else(|| "ssh".into(), OsStr::to_owned);
    let mut forward = Forward::start(&program, dest, remote, Login::Batch)?;
    let patience = stop
        .left()
        .map_or(SSH_PATIENCE, |left| left.min(SSH_PATIENCE));
    forward.wait_ready(patience, || stop.is_cancelled())?;
    Ok(Reached {
        socket: forward.socket().to_path_buf(),
        _forward: Some(forward),
        _relay: None,
    })
}

/// The relay to the TLS listener at `addr`, once its certificate is the
/// pinned one. The token is the file `tokens/NAME` next to the hosts file,
/// readable by its owner alone; it is never in the hosts file.
#[cfg(unix)]
fn relay(name: &str, addr: &str, pin: &str, files: &Files<'_>) -> Result<Reached, Refusal> {
    use crate::tls::{Relay, StartError, TOKEN_LEN, unhex};

    let pin = unhex::<32>(pin).ok_or("the pin is not 64 hex digits")?;
    let file = files
        .hosts
        .and_then(Path::parent)
        .ok_or("no hosts file: set XDG_CONFIG_HOME or HOME")?
        .join("tokens")
        .join(name);
    let token = unhex::<TOKEN_LEN>(&read_token(&file)?)
        .ok_or_else(|| format!("{}: not 64 hex digits", file.display()))?;
    let relay = Relay::start(addr, pin, token).map_err(|e| match e {
        StartError::Changed(why) => Refusal::Pinned(why),
        StartError::Failed(why) => Refusal::Other(why),
    })?;
    Ok(Reached {
        socket: relay.socket().to_path_buf(),
        _forward: None,
        _relay: Some(relay),
    })
}

/// The token file's text, refused unless it is a regular file that only
/// its owner can read (as the server's key and token files are).
#[cfg(unix)]
fn read_token(file: &Path) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;

    let shown = file.display();
    let meta = std::fs::metadata(file)
        .map_err(|e| format!("{shown}: {e} (put the host's token there, mode 0600)"))?;
    if !meta.is_file() || meta.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "{shown}: must be a regular file only its owner can access (chmod 600)"
        ));
    }
    std::fs::read_to_string(file).map_err(|e| format!("{shown}: {e}"))
}

#[cfg(not(unix))]
fn relay(_: &str, _: &str, _: &str, _: &Files<'_>) -> Result<Reached, Refusal> {
    Err(Refusal::Other("TLS hosts need Unix".to_owned()))
}

#[cfg(windows)]
fn forward(_: &str, _: &Path, _: &Files<'_>, _: &Stop) -> Result<Reached, String> {
    Err(NO_SSH.to_owned())
}

// Only the Unix token-file test lives here.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_token_file_others_can_read_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("rusty-mux-ctl-token-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("box");
        std::fs::write(&file, "ab\n").expect("token");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        assert!(read_token(&file).unwrap_err().contains("only its owner"));
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        assert_eq!(read_token(&file).as_deref(), Ok("ab\n"));
        assert!(
            read_token(&dir.join("none"))
                .unwrap_err()
                .contains("mode 0600")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
