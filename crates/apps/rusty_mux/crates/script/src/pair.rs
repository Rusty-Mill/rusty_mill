//! What a client needs to make a pairing token with `rusty-mux-ctl pair` on
//! this host (C57, docs/projects/mux/PAIRING.md): where the server's pairing
//! file is, the address a device reaches it at, the principal check and the
//! consent text. Shared by the TUI and GUI overlays so both ask the same
//! thing and run the same command. No wire message: ctl edits the file.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// Longest principal typed (`ts-node:` plus a node name, or a login).
pub const MAX_PRINCIPAL: usize = 128;

/// Where and how ctl makes tokens, from the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub(crate) ctl: String,
    pub(crate) file: String,
    pub(crate) address: String,
    pub(crate) fingerprint: Option<String>,
    /// Set when the server is on another host: ctl runs there over `ssh`.
    pub(crate) remote: Option<Remote>,
}

/// A server on another host, reached by `ssh HOST CTL pair ...` (D515, D229).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Remote {
    pub(crate) ssh: String,
    pub(crate) host: String,
}

impl Settings {
    /// Reads `RUSTY_MUX_PAIR_FILE` (the pairing file of the server on this
    /// host, whose directory must exist), `RUSTY_MUX_PAIR_ADDRESS` (the
    /// `HOST:PORT` of its tailnet listener, as the phone reaches it),
    /// optionally `RUSTY_MUX_PAIR_FINGERPRINT` and `RUSTY_MUX_CTL`.
    /// With `RUSTY_MUX_PAIR_SSH=HOST` the server is on HOST instead: the
    /// file is its absolute path there, ctl is `RUSTY_MUX_REMOTE_CTL` (as
    /// shell text) and `ssh` is `RUSTY_MUX_SSH`; the login must not ask, so
    /// a key or an agent is needed. The error says what to set.
    pub fn from_env(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let need = |name: &str| {
            get(name)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("set {name} to pair a device from here"))
        };
        let file = need("RUSTY_MUX_PAIR_FILE")?;
        let address = need("RUSTY_MUX_PAIR_ADDRESS")?;
        let set = |name: &str| get(name).filter(|v| !v.is_empty());
        let (remote, ctl) = match set("RUSTY_MUX_PAIR_SSH") {
            Some(host) => {
                check_host(&host)?;
                if !file.starts_with('/') {
                    return Err(format!(
                        "{file}: RUSTY_MUX_PAIR_FILE must be absolute on {host}"
                    ));
                }
                let ssh = set("RUSTY_MUX_SSH").unwrap_or_else(|| "ssh".into());
                let ctl = set("RUSTY_MUX_REMOTE_CTL").unwrap_or_else(|| "rusty-mux-ctl".into());
                (Some(Remote { ssh, host }), ctl)
            }
            None => {
                let parent = Path::new(&file)
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty());
                if !parent.is_none_or(Path::is_dir) {
                    return Err(format!(
                        "{file}: its directory is not on this host; set RUSTY_MUX_PAIR_SSH to pair on another host"
                    ));
                }
                (
                    None,
                    set("RUSTY_MUX_CTL").unwrap_or_else(|| "rusty-mux-ctl".into()),
                )
            }
        };
        Ok(Self {
            ctl,
            file,
            address,
            fingerprint: set("RUSTY_MUX_PAIR_FINGERPRINT"),
            remote,
        })
    }

    /// The arguments of the `pair` command that makes a token named `name`
    /// for `principal`, already confirmed.
    fn args(&self, name: &str, principal: &str) -> Vec<String> {
        let mut args = vec![
            "pair".into(),
            name.into(),
            "--for".into(),
            principal.into(),
            "--address".into(),
            self.address.clone(),
            "--file".into(),
            self.file.clone(),
        ];
        if let Some(f) = &self.fingerprint {
            args.extend(["--fingerprint".into(), f.clone()]);
        }
        args.push("--yes".into());
        args
    }

    /// The program and arguments that run `args` through ctl: ctl itself
    /// here, or `ssh` running it on the server's host. Over ssh every word
    /// is quoted for the remote shell, the principal being typed by a person;
    /// the login never asks, since the overlay has no terminal for it.
    fn command(&self, args: Vec<String>) -> (String, Vec<String>) {
        let Some(remote) = &self.remote else {
            return (self.ctl.clone(), args);
        };
        let words: Vec<String> = args.iter().map(|a| shell_quote(a)).collect();
        let mut argv: Vec<String> = ["-T", "-o", "BatchMode=yes", "-o", "ClearAllForwardings=yes"]
            .into_iter()
            .map(String::from)
            .collect();
        argv.extend([
            "--".into(),
            remote.host.clone(),
            format!("{} {}", self.ctl, words.join(" ")),
        ]);
        (remote.ssh.clone(), argv)
    }

    /// Makes the token and returns the lines ctl printed: the QR code, the
    /// link, and when it is valid until. The name is from the clock, so a
    /// second token does not clash with the first.
    pub fn mint(&self, principal: &str) -> Result<Vec<String>, String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let args = self.args(&format!("tui-{now}"), principal);
        let (program, argv) = self.command(args);
        let out = Command::new(&program)
            .args(argv)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("{program}: {e}"))?;
        if !out.status.success() {
            let text = String::from_utf8_lossy(&out.stderr);
            return Err(text.trim().lines().next().unwrap_or("pair failed").into());
        }
        let text = String::from_utf8(out.stdout).map_err(|_| "ctl printed no text".to_string())?;
        Ok(text.lines().map(str::to_owned).collect())
    }
}

impl Settings {
    /// Settings from explicit parts, for a caller that does not read the
    /// environment (tests, a config).
    #[must_use]
    pub fn new(ctl: String, file: String, address: String, fingerprint: Option<String>) -> Self {
        Self {
            ctl,
            file,
            address,
            fingerprint,
            remote: None,
        }
    }

    /// The same settings with the server on `host`, reached by `ssh` (the
    /// program, such as `ssh`), for tests.
    #[must_use]
    pub fn on_host(mut self, ssh: String, host: String) -> Self {
        self.remote = Some(Remote { ssh, host });
        self
    }
}

/// Whether `text` is a principal to admit: `ts:LOGIN` or `ts-node:NAME`; ctl checks the rest.
pub fn principal_ok(text: &str) -> bool {
    let rest = text
        .strip_prefix("ts-node:")
        .or_else(|| text.strip_prefix("ts:"));
    rest.is_some_and(|r| !r.is_empty()) && !text.contains(char::is_whitespace)
}

/// What admitting `principal` grants, as `rusty-mux-ctl pair` says it.
pub fn consent(principal: &str) -> String {
    let scope = if principal.starts_with("ts-node:") {
        "this node only"
    } else {
        "all devices of this login"
    };
    format!(
        "admits {principal} ({scope}), with account-level power: its blocks run as the server's account"
    )
}

/// A host name, `user@host` or address, refusing anything else: an option,
/// whitespace or shell characters. Win32-OpenSSH 9.5 predates OpenSSH
/// 9.6's own check, and a `ProxyCommand` with `%h` would hand them to a
/// shell (CVE-2023-51385).
pub fn check_host(host: &str) -> Result<(), String> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "._-@:[]".contains(c);
    match host {
        "" => Err("--ssh needs a host".into()),
        _ if host.starts_with('-') => Err(format!("{host}: --ssh host may not start with -")),
        _ if !host.chars().all(allowed) => Err(format!(
            "{host}: --ssh host may hold only letters, digits and . _ - @ : [ ]"
        )),
        _ => Ok(()),
    }
}

/// `word` as one POSIX shell word: single quotes, with each `'` closed,
/// escaped and reopened.
#[must_use]
pub fn shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests;
