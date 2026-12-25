//! Starts, watches and stops RLBot v5 bot and script processes (RLBOT-PORT.md section 1, "How bots
//! and scripts are started", and build step 4).
//!
//! The contract, as RLBot v5 specifies it: run `run_command` (`run_command_linux` on Linux, when set)
//! in a shell, with the working directory `root_dir`, and the environment of this process plus the
//! bot's `[settings.environment]` plus `RLBOT_SERVER_PORT` and `RLBOT_AGENT_ID` (these two win). The
//! shell is `sh -c` on Unix and `cmd /S /C "<command>"` on Windows. The command string is handed to that shell
//! verbatim and nothing else is interpolated: no `{port}` substitution, no quoting added beyond
//! the one pair `/S` strips. An empty
//! or absent command means "the user starts it themselves": nothing is launched.
//!
//! On Unix each child leads its own process group so the shell's own children are stopped too.
//! Stopping is polite first (`SIGTERM` to the group; `taskkill /T` on Windows), then a kill
//! (`SIGKILL` to the group; `taskkill /T /F`) after a timeout. Both go through the system `kill` and
//! `taskkill` programs, because this crate forbids `unsafe` and has no dependencies. A Windows
//! console program usually ignores the polite `taskkill`, so there the timeout is the normal path.
//!
//! Dropping a [`Launcher`] kills every child it still owns. Sandboxing bots is out of scope.
use rb_rlbot_match::BotConfig;
use std::{
    collections::BTreeMap,
    fmt, io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// How often waits poll the children.
const POLL: Duration = Duration::from_millis(20);

/// How long teardown waits, after the final kill, for a group to be confirmed gone.
const KILL_CONFIRM: Duration = Duration::from_secs(5);

/// Everything needed to start one process.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessSpec {
    /// Shown in errors: the bot's name.
    pub name: String,
    pub agent_id: String,
    pub root_dir: PathBuf,
    /// The shell command line, already chosen for this platform.
    pub command: String,
    pub environment: BTreeMap<String, String>,
}

impl ProcessSpec {
    /// The spec for `bot` on this platform, or `None` when it has no command to run (the user
    /// starts it themselves).
    pub fn for_bot(bot: &BotConfig) -> Option<ProcessSpec> {
        let linux = cfg!(target_os = "linux")
            .then(|| bot.run_command_linux.as_deref())
            .flatten();
        let command = linux.or(bot.run_command.as_deref())?.trim();
        (!command.is_empty()).then(|| ProcessSpec {
            name: bot.name.clone(),
            agent_id: bot.agent_id.clone(),
            root_dir: bot.root_dir.clone(),
            command: command.to_string(),
            environment: bot.environment.clone(),
        })
    }
}

/// Why a launch or a run failed; every variant names the bot.
#[derive(Debug)]
pub enum LaunchError {
    /// The process could not be started.
    Spawn { name: String, source: io::Error },
    /// The process ended with a non-zero status; `code` is `None` when a signal ended it.
    Failed { name: String, code: Option<i32> },
    /// A wait ran out before every process ended.
    Timeout { names: Vec<String> },
    /// Teardown could not confirm these bots' processes are gone, or a stop signal failed. They
    /// stay owned by the launcher, so another `shutdown` (or drop) tries again.
    Teardown { names: Vec<String>, detail: String },
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LaunchError::Spawn { name, source } => {
                write!(f, "bot `{name}` did not start: {source}")
            }
            LaunchError::Failed {
                name,
                code: Some(c),
            } => {
                write!(f, "bot `{name}` exited with status {c}")
            }
            LaunchError::Failed { name, code: None } => {
                write!(f, "bot `{name}` was ended by a signal")
            }
            LaunchError::Timeout { names } => write!(f, "still running: {}", names.join(", ")),
            LaunchError::Teardown { names, detail } => {
                write!(
                    f,
                    "teardown of {} not confirmed: {detail}",
                    names.join(", ")
                )
            }
        }
    }
}

impl std::error::Error for LaunchError {}

/// A process that has ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    pub name: String,
    /// `None` when a signal ended it.
    pub code: Option<i32>,
}

impl Exit {
    /// `Ok` for status 0, otherwise the error naming the bot.
    pub fn into_result(self) -> Result<(), LaunchError> {
        match self.code {
            Some(0) => Ok(()),
            code => Err(LaunchError::Failed {
                name: self.name,
                code,
            }),
        }
    }
}

/// One owned process group. On Unix `leader` is the shell (`None` once reaped) and `pgid` stays
/// owned until no live member is left, even after the shell has gone. Windows has no group
/// handle, so there the entry ends with the shell.
struct Running {
    name: String,
    leader: Option<Child>,
    pgid: u32,
}

/// Owns the child processes of one match. Dropping it kills what is left.
pub struct Launcher {
    server_port: u16,
    running: Vec<Running>,
}

impl Launcher {
    /// `server_port` is what children get as `RLBOT_SERVER_PORT`.
    pub fn new(server_port: u16) -> Launcher {
        Launcher {
            server_port,
            running: Vec::new(),
        }
    }

    /// Starts `bot` if it has a command; returns whether anything was started.
    pub fn start_bot(&mut self, bot: &BotConfig) -> Result<bool, LaunchError> {
        match ProcessSpec::for_bot(bot) {
            Some(spec) => self.start(&spec).map(|()| true),
            None => Ok(false),
        }
    }

    /// Starts one process and keeps its handle.
    pub fn start(&mut self, spec: &ProcessSpec) -> Result<(), LaunchError> {
        let mut cmd = shell(&spec.command);
        // An empty root_dir (a bare `bot.toml` path has an empty parent) means the current
        // directory; an empty path would make the spawn fail with ENOENT.
        let root_dir = if spec.root_dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            spec.root_dir.as_path()
        };
        cmd.current_dir(root_dir)
            .envs(&spec.environment)
            .env("RLBOT_SERVER_PORT", self.server_port.to_string())
            .env("RLBOT_AGENT_ID", &spec.agent_id)
            .stdin(Stdio::null());
        let child = cmd.spawn().map_err(|source| LaunchError::Spawn {
            name: spec.name.clone(),
            source,
        })?;
        self.running.push(Running {
            name: spec.name.clone(),
            pgid: child.id(),
            leader: Some(child),
        });
        Ok(())
    }

    /// How many started processes (shells) have not been seen to end.
    pub fn running(&self) -> usize {
        self.running.iter().filter(|r| r.leader.is_some()).count()
    }

    /// How many process groups are still owned after their shell ended because a descendant is
    /// alive. Always 0 on Windows, where descendants of an exited shell are not tracked.
    pub fn lingering(&self) -> usize {
        self.running.iter().filter(|r| r.leader.is_none()).count()
    }

    /// Reaps every shell that has ended since the last call and reports it. A group whose shell
    /// ended stays owned (see [`Launcher::lingering`]) until none of its members is alive.
    pub fn poll(&mut self) -> Vec<Exit> {
        let mut exits = Vec::new();
        for r in &mut self.running {
            let Some(child) = r.leader.as_mut() else {
                continue;
            };
            // A wait error leaves the handle in place; teardown still covers it.
            if let Ok(Some(status)) = child.try_wait() {
                exits.push(Exit {
                    name: r.name.clone(),
                    code: status.code(),
                });
                r.leader = None;
            }
        }
        // Forget a group only when it is confirmed empty. If that cannot be read it stays owned.
        self.running
            .retain(|r| r.leader.is_some() || group::has_live_members(r.pgid) != Ok(false));
        exits
    }

    /// Waits up to `timeout` for every shell to end. The first failing exit is the error.
    /// Descendants that outlive their shell do not hold the wait; `shutdown` and drop own them.
    pub fn wait_all(&mut self, timeout: Duration) -> Result<(), LaunchError> {
        let deadline = Instant::now() + timeout;
        let mut first_failure = None;
        while self.running() > 0 {
            for exit in self.poll() {
                if let Err(e) = exit.into_result() {
                    first_failure.get_or_insert(e);
                }
            }
            if self.running() == 0 || Instant::now() >= deadline {
                break;
            }
            thread::sleep(POLL);
        }
        if let Some(e) = first_failure {
            return Err(e);
        }
        match self.running() {
            0 => Ok(()),
            _ => Err(LaunchError::Timeout {
                names: self
                    .running
                    .iter()
                    .filter(|r| r.leader.is_some())
                    .map(|r| r.name.clone())
                    .collect(),
            }),
        }
    }

    /// Stops everything owned: `SIGTERM` (`taskkill /T`) to every group, a wait of up to `grace`,
    /// then `SIGKILL` (`taskkill /T /F`) to what is left and a bounded wait for confirmation.
    /// Returns how many groups needed the kill. A group is released only once it is confirmed
    /// gone; anything unconfirmed, and any signal that failed, comes back as
    /// [`LaunchError::Teardown`] and stays owned so a later call or drop retries.
    pub fn shutdown(&mut self, grace: Duration) -> Result<usize, LaunchError> {
        let mut problems = Vec::new();
        for r in &self.running {
            if let Err(e) = group::signal(r, false) {
                problems.push(format!("`{}`: polite stop: {e}", r.name));
            }
        }
        self.wait_until_gone(grace);
        let killed = self.running.len();
        for r in &self.running {
            if let Err(e) = group::signal(r, true) {
                problems.push(format!("`{}`: kill: {e}", r.name));
            }
        }
        self.wait_until_gone(KILL_CONFIRM);
        self.finish(killed, problems)
    }

    fn wait_until_gone(&mut self, limit: Duration) {
        let deadline = Instant::now() + limit;
        loop {
            self.poll();
            if self.running.is_empty() || Instant::now() >= deadline {
                return;
            }
            thread::sleep(POLL);
        }
    }

    fn finish(&mut self, killed: usize, mut problems: Vec<String>) -> Result<usize, LaunchError> {
        if self.running.is_empty() {
            // Everything is confirmed gone; a failed signal to a group that then vanished is moot.
            return Ok(killed);
        }
        let names: Vec<String> = self.running.iter().map(|r| r.name.clone()).collect();
        problems.push(format!("not confirmed gone: {}", names.join(", ")));
        Err(LaunchError::Teardown {
            names,
            detail: problems.join("; "),
        })
    }
}

impl Drop for Launcher {
    fn drop(&mut self) {
        let mut problems = Vec::new();
        for r in &self.running {
            if let Err(e) = group::signal(r, true) {
                problems.push(format!("`{}`: kill: {e}", r.name));
            }
        }
        self.wait_until_gone(KILL_CONFIRM);
        if let Err(e) = self.finish(0, problems) {
            eprintln!("rb_rlbot_launch: {e}");
        }
    }
}

#[cfg(unix)]
fn shell(command: &str) -> Command {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg(command).process_group(0);
    cmd
}

#[cfg(windows)]
fn shell(command: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new("cmd");
    // `/S` makes cmd strip exactly the outer quote pair we add. Without it, a command that starts
    // with a quoted path and has more quotes (`"C:\a b\bot.exe" run "x"`) is mangled.
    cmd.args(["/S", "/C"]).raw_arg(format!("\"{command}\""));
    cmd
}

/// Group-level signalling and liveness. Unix: the process group led by the shell. Windows: the
/// shell's tree through `taskkill`, only while the shell itself is still alive.
mod group {
    use super::Running;
    #[cfg(not(target_os = "linux"))]
    use super::Stdio;
    #[cfg(not(target_os = "linux"))]
    use std::process::Command;

    /// Sends the polite (`force == false`) or the final signal to the whole group or tree. A
    /// group that is already gone is not an error.
    #[cfg(target_os = "linux")]
    pub(super) fn signal(r: &Running, force: bool) -> Result<(), String> {
        use rusty_libc::{signal, Errno};
        // A group with no live member may have had its id reused: never signal that.
        if has_live_members(r.pgid) == Ok(false) {
            return Ok(());
        }
        let sig = if force {
            signal::SIGKILL
        } else {
            signal::SIGTERM
        };
        match rusty_libc::process::killpg(r.pgid as i32, sig) {
            Ok(()) => Ok(()),
            Err(e) if e == Errno::ESRCH => Ok(()),
            Err(e) => Err(format!("killpg({}): {e}", r.pgid)),
        }
    }

    /// Other Unix: the system `kill` program; its failure only counts when the group still exists.
    #[cfg(all(unix, not(target_os = "linux")))]
    pub(super) fn signal(r: &Running, force: bool) -> Result<(), String> {
        let sig = if force { "-KILL" } else { "-TERM" };
        let target = format!("-{}", r.pgid);
        let ok = Command::new("kill")
            .args([sig, "--", &target])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("running kill: {e}"))?
            .success();
        match ok || has_live_members(r.pgid) == Ok(false) {
            true => Ok(()),
            false => Err(format!("kill {sig} {target} failed")),
        }
    }

    /// Whether any non-zombie process is in group `pgid`.
    #[cfg(target_os = "linux")]
    pub(super) fn has_live_members(pgid: u32) -> Result<bool, String> {
        let entries = std::fs::read_dir("/proc").map_err(|e| format!("listing /proc: {e}"))?;
        for entry in entries.flatten() {
            if !entry
                .file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
            {
                continue;
            }
            // The process may exit between the listing and the read: not a member then.
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            // `pid (comm) state ppid pgrp ...`; comm may contain `)` or spaces.
            let Some((_, rest)) = stat.rsplit_once(')') else {
                continue;
            };
            let mut f = rest.split_whitespace();
            let (state, _ppid, pgrp) = (f.next(), f.next(), f.next());
            if pgrp.and_then(|p| p.parse::<u32>().ok()) == Some(pgid)
                && !matches!(state, Some("Z") | Some("X"))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Other Unix: `kill -0` on the group (a zombie member still counts, so this errs towards
    /// "alive" and the bounded wait then reports it instead of hiding it).
    #[cfg(all(unix, not(target_os = "linux")))]
    pub(super) fn has_live_members(pgid: u32) -> Result<bool, String> {
        let target = format!("-{pgid}");
        Command::new("kill")
            .args(["-0", "--", &target])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .map_err(|e| format!("running kill: {e}"))
    }

    /// Windows: `taskkill /T` on the shell. Once the shell has exited its pid can no longer name
    /// the tree, so descendants are not tracked (documented, unverified on a Windows runner).
    #[cfg(windows)]
    pub(super) fn signal(r: &Running, force: bool) -> Result<(), String> {
        let Some(child) = r.leader.as_ref() else {
            return Ok(());
        };
        let mut cmd = Command::new("taskkill");
        cmd.args(["/PID", &child.id().to_string(), "/T"]);
        if force {
            cmd.arg("/F");
        }
        let st = cmd
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("running taskkill: {e}"))?;
        match st.success() {
            true => Ok(()),
            false => Err(format!("taskkill exited with {st}")),
        }
    }

    #[cfg(windows)]
    pub(super) fn has_live_members(_pgid: u32) -> Result<bool, String> {
        Ok(false)
    }
}
