//! Starts, watches and stops RLBot v5 bot and script processes (RLBOT-PORT.md section 1, "How bots
//! and scripts are started", and build step 4).
//!
//! The contract, as RLBot v5 specifies it: run `run_command` (`run_command_linux` on Linux, when set)
//! in a shell, with the working directory `root_dir`, and the environment of this process plus the
//! bot's `[settings.environment]` plus `RLBOT_SERVER_PORT` and `RLBOT_AGENT_ID` (these two win). The
//! shell is `sh -c` on Unix and `cmd /C` on Windows. The command string is handed to that shell
//! verbatim and nothing else is interpolated: no `{port}` substitution, no quoting added. An empty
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
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// How often waits poll the children.
const POLL: Duration = Duration::from_millis(20);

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

struct Running {
    name: String,
    child: Child,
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
        cmd.current_dir(&spec.root_dir)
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
            child,
        });
        Ok(())
    }

    /// How many processes have not been seen to end.
    pub fn running(&self) -> usize {
        self.running.len()
    }

    /// Reaps every process that has ended since the last call and reports it.
    pub fn poll(&mut self) -> Vec<Exit> {
        let mut exits = Vec::new();
        self.running.retain_mut(|r| match r.child.try_wait() {
            Ok(Some(status)) => {
                exits.push(Exit {
                    name: r.name.clone(),
                    code: status.code(),
                });
                false
            }
            // A wait error leaves the handle in place; drop's kill still covers it.
            Ok(None) | Err(_) => true,
        });
        exits
    }

    /// Waits up to `timeout` for every process to end. The first failing exit is the error.
    pub fn wait_all(&mut self, timeout: Duration) -> Result<(), LaunchError> {
        let deadline = Instant::now() + timeout;
        let mut first_failure = None;
        while !self.running.is_empty() {
            for exit in self.poll() {
                if let Err(e) = exit.into_result() {
                    first_failure.get_or_insert(e);
                }
            }
            if self.running.is_empty() || Instant::now() >= deadline {
                break;
            }
            thread::sleep(POLL);
        }
        if let Some(e) = first_failure {
            return Err(e);
        }
        match self.running.is_empty() {
            true => Ok(()),
            false => Err(LaunchError::Timeout {
                names: self.running.iter().map(|r| r.name.clone()).collect(),
            }),
        }
    }

    /// Asks every process to stop, waits up to `grace`, then kills the rest. Returns how many
    /// had to be killed.
    pub fn shutdown(&mut self, grace: Duration) -> usize {
        for r in &self.running {
            signal(&r.child, false);
        }
        let deadline = Instant::now() + grace;
        while !self.running.is_empty() && Instant::now() < deadline {
            self.poll();
            thread::sleep(POLL);
        }
        self.poll();
        self.kill_all()
    }

    fn kill_all(&mut self) -> usize {
        let killed = self.running.len();
        for mut r in self.running.drain(..) {
            signal(&r.child, true);
            // Also the direct handle, in case the group signal found nothing.
            let _ = r.child.kill();
            let _ = r.child.wait();
        }
        killed
    }
}

impl Drop for Launcher {
    fn drop(&mut self) {
        self.kill_all();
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
    cmd.arg("/C").raw_arg(command);
    cmd
}

/// Sends the polite (`force == false`) or the final signal to the child's whole tree. Errors are
/// ignored: the process may already be gone, and the caller kills and reaps the handle after.
#[cfg(unix)]
fn signal(child: &Child, force: bool) {
    let sig = if force { "-KILL" } else { "-TERM" };
    let group = format!("-{}", child.id());
    let _ = Command::new("kill")
        .args([sig, "--", &group])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(windows)]
fn signal(child: &Child, force: bool) {
    let mut cmd = Command::new("taskkill");
    cmd.args(["/PID", &child.id().to_string(), "/T"]);
    if force {
        cmd.arg("/F");
    }
    let _ = cmd.stdout(Stdio::null()).stderr(Stdio::null()).status();
}
