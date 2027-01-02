//! The installed `ssh` and `tailscale`, and the SSH config they belong to.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use crate::{Destination, Error, Machine, Resolved, Route, Target, config, proc, tailnet};

/// How long one call may take. `ssh -G` runs the config's `Match exec`
/// commands, which may hang.
const LIMIT: Duration = Duration::from_secs(5);
/// How many `ssh -G` run at once.
const AT_ONCE: usize = 8;

/// Where to find the programs and the config.
#[derive(Debug, Clone)]
pub struct Tools {
    pub ssh: OsString,
    pub tailscale: OsString,
    /// The home directory, whose `.ssh/config` is read.
    pub home: PathBuf,
}

impl Tools {
    /// `ssh` and `tailscale` from `PATH`, or the programs `NXN_SSH` and
    /// `NXN_TAILSCALE` name, and the user's home.
    pub fn from_env() -> Result<Self, Error> {
        let program = |variable, default: &str| {
            std::env::var_os(variable)
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| default.into())
        };
        let home = std::env::home_dir()
            .filter(|h| !h.as_os_str().is_empty())
            .ok_or_else(|| Error::Config("no home directory".to_owned()))?;
        Ok(Self {
            ssh: program("NXN_SSH", "ssh"),
            tailscale: program("NXN_TAILSCALE", "tailscale"),
            home,
        })
    }

    /// The hosts the user's SSH config names. The system-wide config is not
    /// read for names, though `ssh` still applies it.
    pub fn hosts(&self) -> Result<Vec<Target>, Error> {
        config::hosts(&self.home.join(".ssh").join("config"), &self.home)
    }

    /// What the SSH config makes of `to`, whose user and port count from the
    /// start, since a `Match user` can change the rest.
    ///
    /// This logs in nowhere, but it does evaluate the config: `ssh -G` runs
    /// its `Match exec` commands and may look names up in DNS. Call it when a
    /// person asked for it, not in the background.
    pub fn resolve(&self, to: &Destination) -> Result<Resolved, Error> {
        let port = to.port.map(|p| p.to_string());
        let mut args = vec!["-G"];
        args.extend(to.user.iter().flat_map(|user| ["-l", user]));
        args.extend(port.iter().flat_map(|port| ["-p", port]));
        args.extend(["--", to.target.as_str()]);
        let out = proc::output(&self.ssh, &args, LIMIT)?;
        Resolved::parse(&String::from_utf8_lossy(&out))
    }

    /// [`Self::resolve`] for each of `targets`, several at a time, in order.
    pub fn resolve_all(&self, targets: Vec<Target>) -> Vec<(Target, Result<Resolved, Error>)> {
        let queue = Mutex::new(targets.iter().enumerate());
        let found = Mutex::new(Vec::with_capacity(targets.len()));
        // A worker holds neither lock while it runs `ssh`.
        let take = || held(&queue).next();
        thread::scope(|scope| {
            for _ in 0..AT_ONCE.min(targets.len()) {
                scope.spawn(|| {
                    while let Some((at, target)) = take() {
                        let resolved = self.resolve(&target.clone().into());
                        held(&found).push((at, resolved));
                    }
                });
            }
        });
        let mut found = std::mem::take(&mut *held(&found));
        found.sort_by_key(|(at, _)| *at);
        targets
            .into_iter()
            .zip(found.into_iter().map(|(_, resolved)| resolved))
            .collect()
    }

    /// The other machines of the tailnet.
    pub fn machines(&self) -> Result<Vec<Machine>, Error> {
        tailnet::parse(&proc::output(
            &self.tailscale,
            &["status", "--json"],
            LIMIT,
        )?)
    }

    /// The route to `target`, given the tailnet's `machines`.
    pub fn route(&self, target: &Target, machines: &[Machine]) -> Result<Route, Error> {
        Route::to(target, machines, |name| self.resolve(name))
    }

    /// The command that opens SSH to `target`. `ssh` itself asks for
    /// passwords and checks host keys, in the terminal it runs in.
    pub fn connect(&self, target: &Target) -> Command {
        let mut command = Command::new(&self.ssh);
        command.arg("--").arg(target.as_str());
        command
    }
}

/// The lock, also after a panic elsewhere: both hold whole entries only.
fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}
