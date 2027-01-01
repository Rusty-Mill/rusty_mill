//! The `portfolio-cli` adapter: runs PI's read-only queries as subprocesses
//! with a fixed argument vector (no shell, no interpolation), a timeout and
//! an output cap, and hands the stdout to [`wire`](super::wire). Nothing here
//! writes to PI: the one file written is the non-secret request document PI's
//! CLI reads by path, in the temp directory, removed on drop.

use super::wire::{self, Query, Scope};
use super::{Entity, EntityKind, Finding, Page, PortfolioSource, SourceError};
use crate::pipe::{Pipe, hide_console, readable};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long a query may run before it is killed.
pub const TIMEOUT: Duration = Duration::from_secs(30);
/// The most stdout read; a larger reply fails the call.
pub const MAX_OUTPUT: usize = 8 * 1024 * 1024;
/// stderr kept for the error line.
const STDERR_KEEP: usize = 4096;
const BINDING_HINT: &str = "run development and derive again";

/// Paths only (PT6). The policy is the operator's: never written or widened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub cli: PathBuf,
    pub database: PathBuf,
    pub registry_id: String,
    pub policy: PathBuf,
    /// `sync_config` and `derived`, together; without them no activity query runs.
    pub activity: Option<(PathBuf, PathBuf)>,
    pub scope: Scope,
}

/// What a finished process left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// `None` when a signal ended it.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs `program args` to completion. Failure to start, a timeout or an
/// over-long reply is an `Err` with the reason.
pub trait Runner {
    fn run(&self, program: &Path, args: &[OsString]) -> Result<Output, String>;
}

/// The real runner: one child process, killed at `timeout`.
pub struct Process {
    pub timeout: Duration,
    pub max_output: usize,
}

impl Default for Process {
    fn default() -> Self {
        Process {
            timeout: TIMEOUT,
            max_output: MAX_OUTPUT,
        }
    }
}

/// Live reader threads of one call, so a test can see that this call's
/// readers ended without counting any other call's.
type Live = Arc<AtomicUsize>;

/// Counts one reader in `live` until dropped, however the thread ends.
struct Count(Live);

impl Count {
    fn new(live: &Live) -> Self {
        live.fetch_add(1, Ordering::SeqCst);
        Count(Arc::clone(live))
    }
}

impl Drop for Count {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

const TIMED_OUT: &str = "portfolio-cli timed out";

type Drained = Result<(Vec<u8>, bool), String>;

/// Reads to the end, keeping at most `cap` bytes and draining the rest so the
/// child never blocks on a full pipe. Returns the bytes and whether it overran.
/// A read error is a failure, not an end of output; a pipe still open at `last`
/// (a descendant holds it) is a timeout.
fn drain(mut r: impl Pipe, cap: usize, last: Instant) -> Drained {
    let (mut kept, mut over, mut buf) = (Vec::new(), false, [0u8; 8192]);
    while readable(&r, last) {
        match r.read(&mut buf) {
            Ok(0) => return Ok((kept, over)),
            Ok(n) => {
                let room = cap.saturating_sub(kept.len()).min(n);
                kept.extend_from_slice(&buf[..room]);
                over |= room < n;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("cannot read portfolio-cli output: {}", e.kind())),
        }
    }
    Err(TIMED_OUT.into())
}

/// Collects `r` on its own thread, which ends at EOF or at `last`, whichever
/// comes first; the result arrives on the channel.
fn collect(r: impl Pipe, cap: usize, last: Instant, live: &Live) -> mpsc::Receiver<Drained> {
    let (tx, rx) = mpsc::channel();
    let count = Count::new(live);
    std::thread::spawn(move || {
        let _count = count;
        let _ = tx.send(drain(r, cap, last));
    });
    rx
}

/// The reader's answer by `deadline`. The caller's wait is bounded on its own,
/// so a reader that is late, gone or never scheduled still ends the call.
fn await_read(rx: &mpsc::Receiver<Drained>, deadline: Instant) -> Drained {
    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| TIMED_OUT.to_owned())?
}

/// The CLI's process: piped, and without the board token, which no query needs.
fn command(program: &Path, args: &[OsString]) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(&mut cmd);
    rusty_term::child_env::scrub(&mut cmd);
    cmd
}

impl Runner for Process {
    fn run(&self, program: &Path, args: &[OsString]) -> Result<Output, String> {
        self.run_counted(program, args, &Live::default())
    }
}

impl Process {
    /// [`Runner::run`], counting its reader threads in `live`.
    fn run_counted(
        &self,
        program: &Path,
        args: &[OsString],
        live: &Live,
    ) -> Result<Output, String> {
        let mut child = command(program, args)
            .spawn()
            .map_err(|e| format!("cannot run portfolio-cli: {}", e.kind()))?;
        let (out, err) = match (child.stdout.take(), child.stderr.take()) {
            (Some(o), Some(e)) => (o, e),
            _ => return Err("cannot run portfolio-cli: no pipes".into()),
        };
        let deadline = Instant::now() + self.timeout;
        let (out, err) = (
            collect(out, self.max_output, deadline, live),
            collect(err, STDERR_KEEP, deadline, live),
        );
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(TIMED_OUT.into());
                }
                Err(e) => return Err(format!("cannot wait for portfolio-cli: {}", e.kind())),
            }
        };
        // A descendant that inherited the pipes can hold them open after the
        // child exits, so the deadline covers collecting output too. The reader
        // threads stop at it even if the pipes stay open.
        let (stdout, over) = await_read(&out, deadline)?;
        let (stderr, _) = await_read(&err, deadline)?;
        if over {
            return Err("portfolio-cli reply too large".into());
        }
        Ok(Output {
            code: status.code(),
            stdout,
            stderr,
        })
    }
}

/// The request document on disk for one call; removed when dropped.
struct RequestFile(PathBuf);

impl RequestFile {
    fn create(body: &str) -> Result<Self, SourceError> {
        static N: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "wheelhouse-pi-{}-{}.json",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        let write = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, body.as_bytes()));
        write
            .map(|()| RequestFile(path.clone()))
            .map_err(|e| SourceError::Failed(format!("cannot write request: {}", e.kind())))
    }
}

impl Drop for RequestFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The CLI-backed [`PortfolioSource`].
pub struct CliSource<R: Runner> {
    config: Config,
    runner: R,
}

impl<R: Runner> CliSource<R> {
    pub fn new(config: Config, runner: R) -> Self {
        CliSource { config, runner }
    }

    /// The fixed argument vector for `query`, request file at `request`.
    fn argv(&self, query: Query, request: &Path) -> Vec<OsString> {
        let c = &self.config;
        let mut a: Vec<OsString> = vec![
            query.command().into(),
            c.database.clone().into_os_string(),
            c.registry_id.clone().into(),
            request.as_os_str().to_owned(),
            c.policy.clone().into_os_string(),
        ];
        if let (Query::Activity, Some((sync, derived))) = (query, &c.activity) {
            a.push(sync.clone().into_os_string());
            a.push(derived.clone().into_os_string());
        }
        a
    }

    /// Runs one query and maps the exit status: 0 complete, 2 partial
    /// (`agent-query` only), 1 or anything else a failure.
    fn call(&self, query: Query) -> Result<(String, bool), SourceError> {
        let file = RequestFile::create(&wire::request(query, &self.config.scope))?;
        let out = self
            .runner
            .run(&self.config.cli, &self.argv(query, &file.0))
            .map_err(SourceError::Failed)?;
        let partial_ok = query.command() == "agent-query";
        match out.code {
            Some(0) => {}
            Some(2) if partial_ok => {}
            _ => return Err(failure(&out)),
        }
        let stdout = String::from_utf8(out.stdout)
            .map_err(|_| SourceError::Failed("reply is not UTF-8".into()))?;
        Ok((stdout, out.code == Some(2)))
    }

    fn agent(&self, query: Query) -> Result<Page<Finding>, SourceError> {
        let (stdout, partial) = self.call(query)?;
        wire::findings(query, &stdout, partial)
    }
}

/// PI's stderr line, or the binding instruction when that is what it says.
fn failure(out: &Output) -> SourceError {
    let err = String::from_utf8_lossy(&out.stderr);
    if err.contains(BINDING_HINT) {
        return SourceError::Binding;
    }
    let line = err
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("no message");
    match out.code {
        Some(c) => SourceError::Failed(format!("portfolio-cli exited {c}: {line}")),
        None => SourceError::Failed(format!("portfolio-cli was stopped: {line}")),
    }
}

fn merge<T>(pages: Vec<Page<T>>) -> Page<T> {
    Page {
        partial: pages.iter().any(|p| p.partial),
        more: pages.iter().any(|p| p.more),
        items: pages.into_iter().flat_map(|p| p.items).collect(),
    }
}

impl<R: Runner> PortfolioSource for CliSource<R> {
    fn entities(&self) -> Result<Page<Entity>, SourceError> {
        let pages = [EntityKind::Project, EntityKind::Repository]
            .into_iter()
            .map(|k| {
                let (stdout, _) = self.call(Query::Entities(k))?;
                wire::entities(&stdout)
            })
            .collect::<Result<_, _>>()?;
        Ok(merge(pages))
    }

    fn findings(&self) -> Result<Page<Finding>, SourceError> {
        let mut queries = vec![Query::Duplicates, Query::Consolidation];
        queries.extend(self.config.activity.as_ref().map(|_| Query::Activity));
        let pages = queries
            .into_iter()
            .map(|q| self.agent(q))
            .collect::<Result<_, _>>()?;
        Ok(merge(pages))
    }
}

#[cfg(test)]
mod tests;
