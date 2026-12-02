//! The runner supervisor. One invocation serves the task's selected run:
//! check out the candidate's base in a fresh clone, apply its diffs in order,
//! execute every profile under the sandbox, store the log, then the report.
//!
//! The supervisor is trusted and holds the run secret; the workload is not
//! and runs confined. A sandbox that cannot be set up means nothing runs and
//! the run is reported as `error`, never as a silent unconfined pass.

use crate::profiles::{self, ProfileSet};
use crate::{fresh_op, now, open_driver};
use rusty_bbp::*;
use rusty_sandbox::{
    ExecOutcome, Executor, Limits, ProcessExecutor, SandboxSpec, Sockets, Termination,
};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command as Proc, Stdio};
use std::time::Duration;

/// How the workload is confined, as recorded in the report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confinement {
    /// `rusty_sandbox`: Landlock, seccomp refusing `socket(2)`, rlimits.
    Sandboxed,
    /// Plain `std::process`, for trusted local runs and tests. Recorded as such.
    Unconfined,
}

impl Confinement {
    /// The policy name written into `Report.sandbox`.
    pub fn label(&self) -> &'static str {
        match self {
            Confinement::Sandboxed => Sandboxed::LABEL,
            Confinement::Unconfined => "unconfined",
        }
    }
}

/// The sandboxed executor. `rusty_sandbox`'s default socket rule only bars
/// the internet; a test workload gets [`Sockets::NoEndpoints`], so it can
/// reach no network, Unix or abstract socket at all (anonymous socketpairs,
/// which rustc needs to start its linker, still work).
pub struct Sandboxed(pub(crate) ProcessExecutor);

impl Sandboxed {
    pub const LABEL: &'static str = "landlock+seccomp:no-endpoints";

    /// `helper` is the `bbp` binary, re-invoked as `bbp __sandbox`.
    /// `state_dir` must lie outside every workload's reach.
    pub fn new(helper: PathBuf, state_dir: &Path) -> Sandboxed {
        Sandboxed(ProcessExecutor::new(
            helper,
            vec!["__sandbox".into()],
            state_dir.to_path_buf(),
        ))
    }
}

impl Executor for Sandboxed {
    type Error = rusty_sandbox::Error;
    fn exec(
        &self,
        spec: &SandboxSpec,
        program: &str,
        args: &[String],
    ) -> Result<ExecOutcome, rusty_sandbox::Error> {
        self.0
            .exec_with(spec, program, args, Stdio::null(), Sockets::NoEndpoints)
    }
}

/// The sandboxed executor with this binary as the helper.
pub fn sandboxed(state_dir: &Path) -> Result<Sandboxed, String> {
    let me = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    Ok(Sandboxed::new(me, state_dir))
}

/// Check that `exec` can confine a workload here: run `/bin/true` under it
/// in `scratch` (made fresh, outside every workload's reach). `Ok` only when
/// the program ran and exited 0, so a kernel without Landlock or seccomp, or
/// a missing helper, fails the probe instead of running unconfined.
pub fn probe<E: Executor>(exec: &E, scratch: &Path) -> Result<(), String>
where
    E::Error: std::fmt::Display,
{
    if scratch.exists() {
        std::fs::remove_dir_all(scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    }
    std::fs::create_dir_all(scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let set = ProfileSet::shell("probe", "true");
    let roots = set
        .read_roots
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect();
    let limits = Limits::new(
        Duration::from_secs(5),
        Duration::from_secs(10),
        set.limits.memory_bytes,
        set.limits.file_bytes,
        set.limits.open_files,
        set.limits.processes,
    )
    .map_err(|e| e.to_string())?;
    let spec = SandboxSpec::new(
        roots,
        vec![scratch.to_path_buf(), PathBuf::from(DEV_NULL)],
        scratch.to_path_buf(),
        set.env,
        limits,
    )
    .map_err(|e| e.to_string())?;
    let out = exec
        .exec(&spec, "/bin/true", &[])
        .map_err(|e| e.to_string())?;
    match out.termination {
        Termination::Exited(0) => Ok(()),
        other => Err(format!(
            "{other:?}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
    }
}

/// [`probe`] with this binary as the sandbox helper, in a private temporary
/// directory that is removed afterwards. What `bbp open --mode claims` runs.
pub fn probe_host() -> Result<(), String> {
    let base = std::env::temp_dir().join(format!("bbp-probe-{}", std::process::id()));
    let exec = sandboxed(&base.join("state"))?;
    let result = probe(&exec, &base.join("work"));
    let _ = std::fs::remove_dir_all(&base);
    result
}

/// An executor that confines nothing. Only for trusted local use; the report
/// says `unconfined` so a reviewer can see it.
pub struct Unconfined;

impl Executor for Unconfined {
    type Error = String;
    fn exec(
        &self,
        spec: &SandboxSpec,
        program: &str,
        args: &[String],
    ) -> Result<ExecOutcome, String> {
        let start = std::time::Instant::now();
        let out = Proc::new(program)
            .args(args)
            .current_dir(spec.cwd())
            .env_clear()
            .envs(spec.env().iter().cloned())
            .output()
            .map_err(|e| format!("spawn {program}: {e}"))?;
        let termination = match out.status.code() {
            Some(c) => Termination::Exited(c),
            None => Termination::Signaled(0),
        };
        Ok(ExecOutcome {
            termination,
            stdout: out.stdout,
            stderr: out.stderr,
            wall: start.elapsed(),
        })
    }
}

fn git(work: &Path, args: &[&str]) -> Result<String, String> {
    git_with_stdin(work, args, &[])
}

/// Run git in `work` with `stdin` as its standard input. A patch travels this
/// way so the supervisor never writes a file into the candidate's checkout,
/// where a tracked or candidate-created symlink could redirect the write.
fn git_with_stdin(work: &Path, args: &[&str], stdin: &[u8]) -> Result<String, String> {
    let out = git_raw(work, args, stdin)?;
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

/// Run git in `work`; its standard output, byte for byte.
fn git_raw(work: &Path, args: &[&str], stdin: &[u8]) -> Result<Vec<u8>, String> {
    let mut child = Proc::new("git")
        .arg("-C")
        .arg(work)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("git: {e}"))?;
    if let Some(mut pipe) = child.stdin.take() {
        // A git that stops reading early reports its own reason below.
        let _ = pipe.write_all(stdin);
    }
    let out = child.wait_with_output().map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// Clone `repo` into `work`, check out `base`, apply `diffs` in order.
/// Returns the resulting tree id. Any failure is an `error` run.
pub fn prepare(repo: &Path, work: &Path, base: &str, diffs: &[Vec<u8>]) -> Result<String, String> {
    if work.exists() {
        std::fs::remove_dir_all(work).map_err(|e| e.to_string())?;
    }
    let out = Proc::new("git")
        .args(["clone", "--quiet", "--no-checkout"])
        .arg(repo)
        .arg(work)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "git clone: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    git(work, &["checkout", "--quiet", base])?;
    for diff in diffs {
        git_with_stdin(work, &["apply", "--index", "-"], diff)?;
    }
    git(work, &["write-tree"])
}

/// #598: [`baseline`] in `<work_root>/baseline`, refused before anything is
/// prepared or run when a private holdout or golden path overlaps what the
/// baseline build reaches: its read roots, the repository or the work root
/// (#597 2.2, the check `run_once` makes before a candidate run). Relative
/// paths are made absolute first (the sandbox takes only absolute ones), and
/// `<work_root>/baseline.lock` is held from checkout through execution, so
/// two opens sharing a work root never run or report each other's checkout.
pub fn isolated_baseline<E: Executor>(
    exec: &E,
    set: &ProfileSet,
    holdout: Option<&crate::holdout::HoldoutSet>,
    repo: &Path,
    work_root: &Path,
    base: &str,
) -> Result<crate::baseline::Baseline, Rejection>
where
    E::Error: std::fmt::Display,
{
    isolated_baseline_gated(exec, set, holdout, repo, work_root, base, &|| Ok(()))
}

/// [`isolated_baseline`] with `ready` asked once the checkout is prepared,
/// just before anything executes: an `Err` is the report's `error` and
/// nothing runs. The #599 canary uses it to refuse a run its caller's
/// deadline can no longer cover (D217).
pub fn isolated_baseline_gated<E: Executor>(
    exec: &E,
    set: &ProfileSet,
    holdout: Option<&crate::holdout::HoldoutSet>,
    repo: &Path,
    work_root: &Path,
    base: &str,
    ready: &dyn Fn() -> Result<(), String>,
) -> Result<crate::baseline::Baseline, Rejection>
where
    E::Error: std::fmt::Display,
{
    let refuse =
        |what: &str, e: String| Rejection::new(Code::BadClaimsConfig, format!("{what}: {e}"));
    let absolute = |p: &Path| {
        std::path::absolute(p).map_err(|e| refuse("path", format!("{}: {e}", p.display())))
    };
    let (repo, work_root) = (absolute(repo)?, absolute(work_root)?);
    if let Some(Err(e)) = holdout.map(|hs| hs.isolated_from(set, &[&repo, &work_root])) {
        return Err(refuse("holdout", e));
    }
    let _held = baseline_lock(&work_root).map_err(|e| refuse("work", e))?;
    Ok(baseline_gated(
        exec,
        set,
        &repo,
        &work_root.join("baseline"),
        base,
        ready,
    ))
}

/// The exclusive lock on `<work_root>/baseline.lock`, waiting for it.
fn baseline_lock(work_root: &Path) -> Result<std::fs::File, String> {
    std::fs::create_dir_all(work_root).map_err(|e| format!("{}: {e}", work_root.display()))?;
    let path = work_root.join("baseline.lock");
    let at = |e: std::io::Error| format!("{}: {e}", path.display());
    let file = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(at)?;
    file.lock().map_err(at)?;
    Ok(file)
}

/// #598: the frozen build suite on a clean checkout of `base`, no diffs,
/// executed by `exec` exactly as a candidate run is. Nothing is reported to
/// the task; the caller decides whether it may open.
pub fn baseline<E: Executor>(
    exec: &E,
    set: &ProfileSet,
    repo: &Path,
    work: &Path,
    base: &str,
) -> crate::baseline::Baseline
where
    E::Error: std::fmt::Display,
{
    baseline_gated(exec, set, repo, work, base, &|| Ok(()))
}

/// [`baseline`], asking `ready` once setup is done (checkout, test listing,
/// scratch directory), immediately before the first sandbox launch.
fn baseline_gated<E: Executor>(
    exec: &E,
    set: &ProfileSet,
    repo: &Path,
    work: &Path,
    base: &str,
    ready: &dyn Fn() -> Result<(), String>,
) -> crate::baseline::Baseline
where
    E::Error: std::fmt::Display,
{
    let checked_out = prepare(repo, work, base, &[]).and_then(|tree| {
        let tests = crate::baseline::test_files(work, &set.test_paths)?;
        Ok((tree, tests))
    });
    match checked_out {
        Ok((tree, tests)) => {
            let o = match execute(exec, set, work, ready) {
                Ok(o) => o,
                Err(refused) => {
                    return crate::baseline::Baseline {
                        base: base.to_owned(),
                        tree: Some(Sha256::of(tree.as_bytes())),
                        status: RunStatus::Error,
                        profiles: vec![],
                        tests,
                        error: Some(refused),
                        skipped: vec![],
                    };
                }
            };
            // No profile ran: the run's own short reason is the explanation.
            let error = (o.status == RunStatus::Error && o.profiles.is_empty())
                .then(|| format!("execute: {}", o.log.trim()));
            crate::baseline::Baseline {
                base: base.to_owned(),
                tree: Some(Sha256::of(tree.as_bytes())),
                status: o.status,
                profiles: o.profiles,
                tests,
                error,
                skipped: vec![],
            }
        }
        Err(e) => crate::baseline::Baseline {
            base: base.to_owned(),
            tree: None,
            status: RunStatus::Error,
            profiles: vec![],
            tests: vec![],
            error: Some(format!("prepare: {e}")),
            skipped: vec![],
        },
    }
}

struct Outcome {
    status: RunStatus,
    profiles: Vec<ProfileResult>,
    log: String,
}

/// Granted read-write to every run: std's null stdio opens it.
const DEV_NULL: &str = "/dev/null";

/// The run's private scratch directory, `<work>.tmp`, made fresh for this
/// execution. Fail closed: a symlink at that path is refused (a planted or
/// stale link would turn its target into a writable sandbox root, since the
/// sandbox follows links when it installs its rules), a stale directory from
/// an earlier attempt is removed first so nothing carries over, and the
/// directory is created exclusively, mode `0700`, then re-checked to be a
/// real directory at that exact path before it is granted.
///
#[cfg(unix)]
fn restrict_to_owner(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("restricting {}: {e}", dir.display()))
}

/// The work root must belong to the user who owns `ours` (the scratch
/// directory just created) and be writable by nobody else.
#[cfg(unix)]
fn root_is_private(root: &Path, ours: &std::fs::Metadata) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let root_meta = std::fs::metadata(root)
        .map_err(|e| format!("inspecting the work root {}: {e}", root.display()))?;
    if root_meta.uid() != ours.uid() {
        return Err(format!(
            "work root {} is owned by uid {}, not by this user ({})",
            root.display(),
            root_meta.uid(),
            ours.uid()
        ));
    }
    if root_meta.mode() & 0o022 != 0 {
        return Err(format!(
            "work root {} is writable by others (mode {:o}); refusing",
            root.display(),
            root_meta.mode() & 0o777
        ));
    }
    Ok(())
}

/// Without Unix ownership there is no invariant to enforce, so a sandboxed
/// run fails closed instead of trusting the work root.
#[cfg(not(unix))]
fn restrict_to_owner(dir: &Path) -> Result<(), String> {
    Err(format!(
        "cannot restrict {} to its owner on this platform",
        dir.display()
    ))
}

#[cfg(not(unix))]
fn root_is_private(root: &Path, _ours: &std::fs::Metadata) -> Result<(), String> {
    Err(format!(
        "cannot verify ownership of the work root {} on this platform",
        root.display()
    ))
}

/// The sandbox helper opens the granted paths by name, so between this
/// check and the grant only the owner of the work root could swap the
/// directory. That is the trust boundary, and it is enforced rather than
/// assumed: the work root must be owned by the user running the runner and
/// writable by nobody else, or the run is refused. The moderator's user is
/// trusted with the task directory already (README, "The moderator").
fn scratch_dir(work: &Path) -> Result<PathBuf, String> {
    let tmp = work.with_extension("tmp");
    match std::fs::symlink_metadata(&tmp) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(format!(
                "{} is a symlink; refusing to grant it",
                tmp.display()
            ));
        }
        Ok(meta) if meta.is_dir() => {
            std::fs::remove_dir_all(&tmp)
                .map_err(|e| format!("removing stale {}: {e}", tmp.display()))?;
        }
        Ok(_) => {
            std::fs::remove_file(&tmp)
                .map_err(|e| format!("removing stale {}: {e}", tmp.display()))?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("inspecting {}: {e}", tmp.display())),
    }
    std::fs::create_dir(&tmp).map_err(|e| format!("creating {}: {e}", tmp.display()))?;
    restrict_to_owner(&tmp)?;
    let meta = std::fs::symlink_metadata(&tmp)
        .map_err(|e| format!("re-checking {}: {e}", tmp.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!("{} changed under us; refusing", tmp.display()));
    }
    // The directory we just made is ours; the work root must be too, and
    // closed to everyone else, or anyone could swap the scratch directory
    // between this check and the helper's grant.
    let root = work.parent().ok_or("work directory has no parent")?;
    root_is_private(root, &meta)?;
    let canonical = tmp
        .canonicalize()
        .map_err(|e| format!("resolving {}: {e}", tmp.display()))?;
    let parent = work
        .parent()
        .ok_or("work directory has no parent")?
        .canonicalize()
        .map_err(|e| format!("resolving the work root: {e}"))?;
    if canonical.parent() != Some(parent.as_path()) {
        return Err(format!(
            "{} resolves outside the work root ({})",
            tmp.display(),
            canonical.display()
        ));
    }
    Ok(canonical)
}

/// Run `set` in the sandbox. `ready` is asked after all setup, just before
/// the first launch; its `Err` is returned as is and nothing is launched.
fn execute<E: Executor>(
    exec: &E,
    set: &ProfileSet,
    work: &Path,
    ready: &dyn Fn() -> Result<(), String>,
) -> Result<Outcome, String>
where
    E::Error: std::fmt::Display,
{
    if set.profiles.is_empty() {
        return Ok(Outcome {
            status: RunStatus::Error,
            profiles: vec![],
            log: "profile set has no profiles\n".into(),
        });
    }
    let mut log = String::new();
    let mut results = Vec::new();
    let mut status = RunStatus::Passed;
    let limits = Limits::new(
        Duration::from_secs(set.limits.cpu_secs.max(1)),
        Duration::from_secs(set.limits.wall_secs.max(1)),
        set.limits.memory_bytes,
        set.limits.file_bytes,
        set.limits.open_files,
        set.limits.processes,
    );
    let limits = match limits {
        Ok(l) => l,
        Err(e) => {
            return Ok(Outcome {
                status: RunStatus::Error,
                profiles: vec![],
                log: format!("invalid limits: {e}"),
            })
        }
    };
    let mut read_roots: Vec<PathBuf> = set.read_roots.iter().map(PathBuf::from).collect();
    read_roots.push(work.to_path_buf());
    // What every toolchain needs beyond the profile's roots, and what the
    // profile cannot name because it is per run: a scratch directory beside
    // the checkout as `TMPDIR` (a linker writes its temp files there; `/tmp`
    // is unreachable), and `/dev/null` read-write, which std opens in the
    // child whenever a process is spawned with a null stdio (cargo starting
    // rustc), so without it no child can be started at all.
    let tmp = match scratch_dir(work) {
        Ok(t) => t,
        Err(e) => {
            return Ok(Outcome {
                status: RunStatus::Error,
                profiles: vec![],
                log: format!("scratch directory: {e}\n"),
            })
        }
    };
    let mut env = set.env.clone();
    if !env.iter().any(|(k, _)| k == "TMPDIR") {
        env.push(("TMPDIR".into(), tmp.to_string_lossy().into_owned()));
    }
    let spec = match SandboxSpec::new(
        read_roots,
        vec![work.to_path_buf(), tmp, PathBuf::from(DEV_NULL)],
        work.to_path_buf(),
        env,
        limits,
    ) {
        Ok(s) => s,
        Err(e) => {
            return Ok(Outcome {
                status: RunStatus::Error,
                profiles: vec![],
                log: format!("invalid sandbox spec: {e}"),
            })
        }
    };
    ready()?;
    for p in &set.profiles {
        log.push_str(&format!(
            "=== {} : {} {}\n",
            p.name,
            p.program,
            p.args.join(" ")
        ));
        match exec.exec(&spec, &p.program, &p.args) {
            Ok(out) => {
                log.push_str(&String::from_utf8_lossy(&out.stdout));
                log.push_str(&String::from_utf8_lossy(&out.stderr));
                let (code, failed) = match out.termination {
                    Termination::Exited(0) => (0, 0),
                    Termination::Exited(c) => {
                        status = worst(status, RunStatus::Failed);
                        (c, 1)
                    }
                    Termination::Signaled(s) => {
                        status = worst(status, RunStatus::Failed);
                        (128 + s, 1)
                    }
                    Termination::TimedOut => {
                        status = RunStatus::Error;
                        (124, 1)
                    }
                };
                log.push_str(&format!("--- {}: exit {code} in {:?}\n", p.name, out.wall));
                results.push(ProfileResult {
                    name: p.name.clone(),
                    exit_code: code,
                    failed,
                });
            }
            Err(e) => {
                status = RunStatus::Error;
                log.push_str(&format!("--- {}: not run: {e}\n", p.name));
                results.push(ProfileResult {
                    name: p.name.clone(),
                    exit_code: 125,
                    failed: 1,
                });
            }
        }
    }
    Ok(Outcome {
        status,
        profiles: results,
        log,
    })
}

fn worst(a: RunStatus, b: RunStatus) -> RunStatus {
    match (a, b) {
        (RunStatus::Error, _) | (_, RunStatus::Error) => RunStatus::Error,
        (RunStatus::Failed, _) | (_, RunStatus::Failed) => RunStatus::Failed,
        _ => RunStatus::Passed,
    }
}

/// The file whose lock a runner holds while it serves `task`.
pub(crate) fn lock_path(dir: &Path, task: &TaskId) -> std::path::PathBuf {
    dir.join("runners")
        .join(format!("{}.lock", Sha256::of(task.0.as_bytes()).hex()))
}

/// Hold through startup, workload cleanup and report publication.
pub(crate) fn lock_task(dir: &Path, task: &TaskId) -> Result<std::fs::File, String> {
    // The worker retains this lock through workload wait, group cleanup and
    // report publication, even if its owning moderator dies in the meantime.
    std::fs::create_dir_all(dir.join("runners")).map_err(|e| e.to_string())?;
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path(dir, task))
        .map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|e| format!("runner already active or lock unavailable: {e}"))?;
    Ok(lock)
}

/// The run a runner serves next: in stage mode the selected run while it has
/// no result; in claims mode the oldest live run with no report.
struct Pending {
    id: RunId,
    candidate: ArtId,
    log: Option<ArtId>,
}

fn pending_run(st: &TaskState) -> Option<Pending> {
    if st.mode == Mode::Claims {
        return st
            .claims
            .runs
            .iter()
            .find(|(_, r)| !r.revoked && r.report.is_none())
            .map(|(id, r)| Pending {
                id: *id,
                candidate: r.candidate,
                log: r.log,
            });
    }
    st.selected_run()
        .filter(|r| r.status.is_none())
        .map(|r| Pending {
            id: r.id,
            candidate: r.candidate,
            log: r.log,
        })
}

/// Every file under `globs` that the staged diffs in `work` add, modify or
/// delete relative to `base` (a rename is a delete and an add). Read from
/// git's NUL-separated output, so any path survives; a path that is not
/// UTF-8 cannot be matched faithfully, so it fails the run closed.
pub fn tests_changed(work: &Path, base: &str, globs: &[String]) -> Result<Vec<TestChange>, String> {
    let raw = git_raw(
        work,
        &[
            "diff",
            "--cached",
            "--name-status",
            "--no-renames",
            "-z",
            base,
        ],
        &[],
    )?;
    let out = String::from_utf8(raw)
        .map_err(|_| "tests_changed: a changed path is not UTF-8; refusing to guess".to_owned())?;
    let mut fields = out.split('\0').filter(|f| !f.is_empty());
    let mut changed = Vec::new();
    while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
        let change = match status.chars().next() {
            Some('A') => FileChange::Added,
            Some('D') => FileChange::Deleted,
            _ => FileChange::Modified,
        };
        if profiles::is_test_path(globs, path) {
            changed.push(TestChange {
                path: path.to_owned(),
                change,
            });
        }
    }
    Ok(changed)
}

/// Serve the task's selected run once. `repo` is a local path to the task's
/// repository; `work_root` holds one checkout per run.
pub fn run_once<E: Executor>(
    dir: &Path,
    task: &TaskId,
    repo: &Path,
    work_root: &Path,
    exec: &E,
    confinement: Confinement,
) -> Result<Response, String>
where
    E::Error: std::fmt::Display,
{
    let _lock = lock_task(dir, task)?;
    let mut d = open_driver(dir, task)?;
    let st = &d.state;
    let claims = st.mode == Mode::Claims;
    if claims && confinement != Confinement::Sandboxed {
        return Err("a claims-mode run executes only sandboxed (--confine sandbox)".into());
    }
    let run = pending_run(st).ok_or("no pending selected run")?;
    let cand = st
        .artifacts
        .get(&run.candidate)
        .ok_or("candidate record missing")?;
    let ArtifactPayload::Candidate(manifest) = &cand.payload else {
        return Err("candidate payload is not a manifest".into());
    };
    // A holdout candidate runs the task's current holdout suite (#597).
    let suite = match (manifest.suite, st.claims.holdout_digest) {
        (Suite::Build, _) => None,
        (Suite::Holdout, Some(d)) => Some((crate::holdout::load(dir, task, d)?, d)),
        (Suite::Holdout, None) => {
            return Err("a holdout run on a task without a holdout suite".into())
        }
    };
    let holdout = suite.is_some();
    let build = profiles::load(dir, task, st.profile_digest)?;
    // #597 2.2: no run starts while a build run could read the suite, checked
    // against this invocation's repository and work root as well.
    if let Some(d) = st.claims.holdout_digest {
        let current = match &suite {
            Some((hs, _)) => hs.clone(),
            None => crate::holdout::load(dir, task, d)?,
        };
        current.isolated_from(&build, &[repo, work_root])?;
    }
    let (set, digest) = match &suite {
        Some((hs, d)) => (hs.run_set(), *d),
        None => (build, st.profile_digest),
    };
    let mut diffs = Vec::new();
    for id in &manifest.diffs {
        let a = st
            .artifacts
            .get(id)
            .ok_or_else(|| format!("{id} missing"))?;
        diffs.push(
            d.store
                .blob_get(&a.blob.sha)
                .map_err(|e| format!("{e:?}"))?,
        );
    }
    let work = work_root.join(format!("run-{}", run.id.0));
    let secret = d.state.secret_for(run.id);
    // A previous invocation stored the log and died before the report (A4:
    // log first, report second). The core accepts one log per run, and the
    // result that log describes died with that invocation, so a fresh
    // execution could only be reported against evidence it did not produce.
    // Report `error` against the log on record and let the human rerun.
    let interrupted = run.log.is_some();
    let mut tests = vec![];
    let (tree, outcome) = if interrupted {
        (
            None,
            Outcome {
                status: RunStatus::Error,
                profiles: vec![],
                log: String::new(),
            },
        )
    } else {
        // A holdout run checks the suite's files first: a changed or
        // planted file fails it before anything executes.
        let suite_ok = match &suite {
            Some((hs, _)) => hs.verify_files(),
            None => Ok(()),
        };
        let prepared = suite_ok
            .and_then(|()| prepare(repo, &work, &manifest.base, &diffs))
            .and_then(|tree| {
                let changed = match claims && !holdout {
                    true => tests_changed(&work, &manifest.base, &set.test_paths)?,
                    false => vec![],
                };
                Ok((tree, changed))
            });
        match prepared {
            Ok((tree, changed)) => {
                tests = changed;
                (
                    Some(Sha256::of(tree.as_bytes())),
                    execute(exec, &set, &work, &|| Ok(())).unwrap_or_else(|refused| Outcome {
                        status: RunStatus::Error,
                        profiles: vec![],
                        log: refused,
                    }),
                )
            }
            Err(e) => (
                None,
                Outcome {
                    status: RunStatus::Error,
                    profiles: vec![],
                    log: format!("prepare: {e}\n"),
                },
            ),
        }
    };
    // #597 2.2: a holdout run's artifact log is a summary; the output stays
    // on the host, where no lens reads it. A recovered run has no output of
    // its own and leaves the host log of the run that died untouched.
    let log_text = match holdout && !interrupted {
        true => {
            let full = crate::holdout::log_path(dir, task, run.id);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("holdout log: {e}"))?;
            }
            rusty_atomic_file::write(&full, outcome.log.as_bytes())
                .map_err(|e| format!("holdout log: {e}"))?;
            crate::holdout::summary(outcome.status, &outcome.profiles)
        }
        false => outcome.log.clone(),
    };
    let log_id = match run.log {
        Some(id) => id,
        None => {
            let log_blob = d.store.blob_put(log_text.as_bytes());
            let logged = d
                .dispatch(
                    &Command::Runner {
                        op: fresh_op(),
                        run: run.id,
                        secret,
                        blob: log_blob,
                        payload: ArtifactPayload::Log,
                    },
                    now(),
                )
                .map_err(|e| format!("{e:?}"))?;
            match logged {
                Response::Stored(id) => id,
                other => return Ok(other),
            }
        }
    };
    let report = Report {
        tests_changed: tests,
        candidate: run.candidate,
        run: run.id,
        profile_digest: digest,
        status: outcome.status,
        profiles: outcome.profiles,
        tree,
        sandbox: confinement.label().into(),
        log: log_id,
    };
    let payload = ArtifactPayload::TestReport(report);
    let bytes = encode_artifact(&payload, b"").map_err(|e| e.to_string())?;
    let blob = d.store.blob_put(&bytes);
    d.dispatch(
        &Command::Runner {
            op: fresh_op(),
            run: run.id,
            secret,
            blob,
            payload,
        },
        now(),
    )
    .map_err(|e| format!("{e:?}"))
}
