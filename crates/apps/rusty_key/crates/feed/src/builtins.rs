//! Built-in filesystem tools: read/list (Phase 1) + write/edit/glob/grep (Phase 6).
//!
//! A [`ToolSpec`](crate::tool::ToolSpec) carries the schema; the async `*_impl`
//! functions are the real bodies the adapter runs. Paths are resolved against
//! the workspace root so policy and execution agree on what a path means.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::error::ToolError;
use crate::exec::{BashStream, LocalExecutor, ToolExecutor};
use crate::tool::{FnTool, ToolRegistry};
use rk_constrain::PolicyError;
use serde_json::Value;

/// Schema specs for the built-ins (what the model sees; see `tests/schema_snapshot.rs`).
mod specs {
    use crate::tool::ToolSpec;

    /// Read a UTF-8 file from the workspace. `path` is workspace-relative.
    pub fn read_file() -> ToolSpec {
        ToolSpec::strings("read_file", &["path"])
    }

    /// List the entries of a directory in the workspace.
    pub fn list_directory() -> ToolSpec {
        ToolSpec::strings("list_directory", &["path"])
    }

    /// Create or overwrite a UTF-8 file (creates parent dirs).
    pub fn write_file() -> ToolSpec {
        ToolSpec::strings("write_file", &["path", "content"])
    }

    /// Replace `old_string` with `new_string` in a file; fails on 0 or 2+ matches.
    pub fn edit_file() -> ToolSpec {
        ToolSpec::strings("edit_file", &["path", "old_string", "new_string"])
    }

    /// List workspace files matching a glob `pattern` (e.g. `src/**/*.rs`).
    pub fn glob() -> ToolSpec {
        ToolSpec::strings("glob", &["pattern"])
    }

    /// Search file contents for a regex `pattern`; capped at 200 matches.
    pub fn grep() -> ToolSpec {
        ToolSpec::strings("grep", &["pattern", "path"])
    }

    /// Run a shell `command` in the workspace; vetted by BashGuard.
    pub fn bash() -> ToolSpec {
        ToolSpec::strings("bash", &["command"])
    }
}

const GREP_CAP: usize = 200;
const BASH_DEFAULT_TIMEOUT_MS: u64 = 30_000;

fn resolve(root: &Path, args: &Value) -> Result<PathBuf, ToolError> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::InvalidArgs("missing string field 'path'".into()))?;
    let p = Path::new(path);
    Ok(if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    })
}

/// Canonicalize `path` (already lexically vetted against `root` by
/// `WorkspacePolicy::before_tool`) and re-verify the *canonical* target is
/// still inside `root` before any fs call opens it. `within_workspace`
/// (`constrain::policy`) is lexical-only and never touches disk, so it cannot
/// see through a symlink committed inside the workspace that resolves
/// outside it (round7 #24) -- every builtin that actually opens a path must
/// close that gap here, right before the syscall.
///
/// Walks up to the nearest existing ancestor first, because the target of
/// `write_file`/`edit_file` may not exist yet; that also catches a
/// symlinked *directory*, not just a symlinked leaf file. Returns the
/// canonical path to operate on; callers that want a pretty relative label
/// for output text should keep using the pre-canonical `resolve()` result
/// via [`rel`] since it already passed the lexical policy check.
fn canonicalize_within(root: &Path, path: &Path) -> Result<PathBuf, ToolError> {
    let canonical_root = root
        .canonicalize()
        .map_err(|_| ToolError::Policy(PolicyError::OutsideWorkspace(root.to_path_buf())))?;

    let mut existing: &Path = path;
    let mut trailing: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        let Some(parent) = existing.parent() else {
            break;
        };
        if let Some(name) = existing.file_name() {
            trailing.push(name.to_os_string());
        }
        existing = parent;
    }

    let mut canonical = existing
        .canonicalize()
        .map_err(|_| ToolError::Policy(PolicyError::OutsideWorkspace(path.to_path_buf())))?;
    for name in trailing.into_iter().rev() {
        canonical.push(name);
    }

    if canonical.starts_with(&canonical_root) {
        Ok(canonical)
    } else {
        Err(ToolError::Policy(PolicyError::OutsideWorkspace(
            path.to_path_buf(),
        )))
    }
}

async fn read_file_impl(root: PathBuf, args: Value) -> Result<String, ToolError> {
    let path = resolve(&root, &args)?;
    let verified = canonicalize_within(&root, &path)?;
    Ok(rusty_tokio::fs::read_to_string(&verified).await?)
}

async fn list_directory_impl(root: PathBuf, args: Value) -> Result<String, ToolError> {
    let path = resolve(&root, &args)?;
    let verified = canonicalize_within(&root, &path)?;
    let mut entries = rusty_tokio::fs::read_dir(&verified).await?;
    let mut names = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names.join("\n"))
}

fn arg_str(args: &Value, key: &str) -> Result<String, ToolError> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| ToolError::InvalidArgs(format!("missing string field '{key}'")))
}

fn rel(root: &Path, p: &Path) -> String {
    // Every caller is building text for the model -- a glob listing, a grep
    // hit, "wrote N bytes to ...". The model addresses these tools with `/`
    // (that is what `pattern` and `path` take), so answer in the same
    // separator rather than handing back `src\a.rs` on Windows and `src/a.rs`
    // everywhere else. Replacing `MAIN_SEPARATOR` rather than `\` leaves a
    // backslash in a Unix filename alone, and is a no-op on Unix anyway.
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

async fn write_file_impl(root: PathBuf, args: Value) -> Result<String, ToolError> {
    let path = resolve(&root, &args)?;
    let verified = canonicalize_within(&root, &path)?;
    let content = arg_str(&args, "content")?;
    if let Some(parent) = verified.parent() {
        rusty_tokio::fs::create_dir_all(parent).await?;
    }
    rusty_tokio::fs::write(&verified, content.as_bytes()).await?;
    Ok(format!(
        "wrote {} bytes to {}",
        content.len(),
        rel(&root, &path)
    ))
}

async fn edit_file_impl(root: PathBuf, args: Value) -> Result<String, ToolError> {
    let path = resolve(&root, &args)?;
    let verified = canonicalize_within(&root, &path)?;
    let old = arg_str(&args, "old_string")?;
    let new = arg_str(&args, "new_string")?;
    let content = rusty_tokio::fs::read_to_string(&verified).await?;
    match content.matches(&old).count() {
        0 => Err(ToolError::InvalidArgs(format!(
            "edit_file: no match for old_string in {}",
            rel(&root, &path)
        ))),
        1 => {
            rusty_tokio::fs::write(&verified, content.replacen(&old, &new, 1).as_bytes()).await?;
            Ok(format!("edited {}", rel(&root, &path)))
        }
        n => Err(ToolError::InvalidArgs(format!(
            "edit_file: old_string matches {n} times in {} (must be unique)",
            rel(&root, &path)
        ))),
    }
}

async fn glob_impl(root: PathBuf, args: Value) -> Result<String, ToolError> {
    let pattern = arg_str(&args, "pattern")?;
    let full = root.join(&pattern);
    let entries = glob::glob(&full.to_string_lossy())
        .map_err(|e| ToolError::InvalidArgs(format!("bad glob pattern: {e}")))?;
    // A glob hit that lexically matched inside the workspace can still be a
    // symlink resolving outside it (round7 #24) -- filter through the same
    // canonical re-check `read_file`/`write_file` use, dropping escapees
    // rather than failing the whole listing (consistent with the existing
    // `filter_map(Result::ok)` soft-fail on individual glob errors below).
    let mut hits: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|p| canonicalize_within(&root, p).is_ok())
        .map(|p| rel(&root, &p))
        .collect();
    hits.sort();
    Ok(hits.join("\n"))
}

/// Recursively collect files under `dir`, skipping VCS/build/state noise.
fn collect_files(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "target" {
            continue;
        }
        if p.is_dir() {
            if recursive {
                collect_files(&p, recursive, out);
            }
        } else {
            out.push(p);
        }
    }
}

async fn grep_impl(root: PathBuf, args: Value) -> Result<String, ToolError> {
    let pattern = arg_str(&args, "pattern")?;
    let re = regex::Regex::new(&pattern)
        .map_err(|e| ToolError::InvalidArgs(format!("bad regex: {e}")))?;
    let start = match args.get("path").and_then(Value::as_str) {
        Some(p) if !p.is_empty() => {
            let raw = resolve(&root, &args)?;
            canonicalize_within(&root, &raw)?
        }
        _ => root.clone(),
    };
    let recursive = args
        .get("recursive")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let mut files = Vec::new();
    if start.is_dir() {
        collect_files(&start, recursive, &mut files);
    } else {
        files.push(start);
    }
    files.sort();

    let mut out = Vec::new();
    for file in files {
        // `collect_files` walks real directory entries, but a subdirectory
        // along the way (or `file` itself) may be a symlink resolving
        // outside the workspace (round7 #24); re-verify and read through the
        // canonical path, skipping escapees the same way an unreadable file
        // is already skipped below.
        let Ok(canonical) = canonicalize_within(&root, &file) else {
            continue;
        };
        let Ok(content) = std::fs::read_to_string(&canonical) else {
            continue;
        };
        for (i, line) in content.lines().enumerate() {
            if re.is_match(line) {
                out.push(format!(
                    "{}:{}: {}",
                    rel(&root, &file),
                    i + 1,
                    line.trim_end()
                ));
                if out.len() >= GREP_CAP {
                    out.push(format!("… (capped at {GREP_CAP} matches)"));
                    return Ok(out.join("\n"));
                }
            }
        }
    }
    Ok(out.join("\n"))
}

/// Drain a child pipe to a buffer, forwarding each chunk to the live sink as it
/// is read. Returns the full captured bytes (so the `ToolOutcome` is unchanged).
async fn drain_pipe<R>(reader: Option<R>, stream: Arc<BashStream>) -> Vec<u8>
where
    R: rusty_tokio::io::AsyncRead + Unpin + Send,
{
    use rusty_tokio::io::AsyncReadExt;
    let mut buf = Vec::new();
    if let Some(mut r) = reader {
        let mut chunk = [0u8; 4096];
        loop {
            match r.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    stream.emit(&String::from_utf8_lossy(&chunk[..n]));
                    buf.extend_from_slice(&chunk[..n]);
                }
            }
        }
    }
    buf
}

/// Waits up to `limit` for the child; `None` means it is still running.
///
/// Polls `try_wait` rather than racing `Child::wait` against a timer:
/// rusty_tokio's `wait` moves the OS handle into a blocking task, so a
/// dropped (timed-out) `wait` would leave `kill` with nothing to signal.
async fn wait_within(
    child: &mut rusty_tokio::process::Child,
    limit: std::time::Duration,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    let deadline = std::time::Instant::now() + limit;
    let mut pause = std::time::Duration::from_millis(1);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Ok(None);
        }
        rusty_tokio::time::sleep(pause.min(left)).await;
        pause = (pause * 2).min(std::time::Duration::from_millis(25));
    }
}

/// How long a killed child gets to exit before the tool gives up on reaping it.
const REAP_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Kills the child and reaps it so it leaves no zombie behind, bounded by
/// [`REAP_LIMIT`]: a failed kill or a child stuck in uninterruptible I/O
/// must not hold up the timeout error. Polls `try_wait`, so the child stays
/// owned here and a later drop can still clean up.
async fn kill_and_reap(child: &mut rusty_tokio::process::Child, limit: std::time::Duration) {
    // Best effort: the caller reports `ToolError::Timeout` either way. A child
    // that outlives the limit is dropped by the caller with `kill_on_drop` set,
    // so rusty_tokio signals it again and detaches a reaper on the current or
    // fallback runtime; no second reaper lives here.
    let _ = child.kill();
    let _ = wait_within(child, limit).await;
}

async fn bash_impl(
    executor: Arc<dyn ToolExecutor>,
    root: PathBuf,
    stream: Arc<BashStream>,
    args: Value,
) -> Result<String, ToolError> {
    use std::process::Stdio;

    let command = arg_str(&args, "command")?;
    let timeout_ms = args
        .get("timeout_ms")
        .and_then(Value::as_u64)
        .unwrap_or(BASH_DEFAULT_TIMEOUT_MS);

    // The executor applies the isolation profile (ADR-0030). Vetting already
    // ran in `constrain`; this governs *how* the vetted command runs. We spawn
    // with piped stdio and drain incrementally so output streams to the sink as
    // it is produced, while still capturing the full text for the outcome.
    let mut cmd = executor.build(&command, &root)?;
    // A child still alive when we give up is killed and reaped by rusty_tokio's
    // drop path instead of lingering as an orphan or zombie.
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn()?;

    let out_reader = child.stdout.take();
    let err_reader = child.stderr.take();
    let out_task = rusty_tokio::spawn(drain_pipe(out_reader, stream.clone()));
    let err_task = rusty_tokio::spawn(drain_pipe(err_reader, stream.clone()));

    let status = match wait_within(&mut child, std::time::Duration::from_millis(timeout_ms)).await {
        Ok(Some(status)) => status,
        Ok(None) => {
            // Kill the process; the detached drains end when its pipes close.
            kill_and_reap(&mut child, REAP_LIMIT).await;
            return Err(ToolError::Timeout);
        }
        Err(e) => return Err(e.into()),
    };

    // Preserve the historical outcome shape: stdout then stderr, trimmed, with a
    // `[exit N]` prefix on failure. A non-zero exit is *data*, not a tool error.
    let out_buf = out_task.await.unwrap_or_default();
    let err_buf = err_task.await.unwrap_or_default();
    let mut combined = String::from_utf8_lossy(&out_buf).into_owned();
    combined.push_str(&String::from_utf8_lossy(&err_buf));
    let combined = combined.trim_end().to_string();
    if status.success() {
        Ok(combined)
    } else {
        Ok(format!(
            "[exit {}]\n{combined}",
            status.code().unwrap_or(-1)
        ))
    }
}

/// Register the built-in filesystem/shell tools, rooted at `workspace`, running
/// `bash` under the default (no-isolation) executor with no live output sink.
pub fn register_builtins(registry: &mut ToolRegistry, workspace: PathBuf) {
    register_builtins_with_executor(
        registry,
        workspace,
        Arc::new(LocalExecutor),
        Arc::new(BashStream::default()),
    );
}

/// Like [`register_builtins`] but with an explicit [`ToolExecutor`] for `bash`
/// (the isolation profile, ADR-0030 / Phase 7B) and a [`BashStream`] the caller
/// can later wire to an adapter to stream live `bash` output.
pub fn register_builtins_with_executor(
    registry: &mut ToolRegistry,
    workspace: PathBuf,
    executor: Arc<dyn ToolExecutor>,
    bash_stream: Arc<BashStream>,
) {
    macro_rules! reg {
        ($desc:expr, $imp:ident) => {{
            let root = workspace.clone();
            registry.insert(Box::new(FnTool::new($desc, move |args| {
                $imp(root.clone(), args)
            })));
        }};
    }
    reg!(specs::read_file(), read_file_impl);
    reg!(specs::list_directory(), list_directory_impl);
    reg!(specs::write_file(), write_file_impl);
    reg!(specs::edit_file(), edit_file_impl);
    reg!(specs::glob(), glob_impl);
    reg!(specs::grep(), grep_impl);
    {
        let root = workspace.clone();
        let exec = executor.clone();
        let stream = bash_stream.clone();
        registry.insert(Box::new(FnTool::new(specs::bash(), move |args| {
            bash_impl(exec.clone(), root.clone(), stream.clone(), args)
        })));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rk-builtins-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(unix)]
    fn symlink_file(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).expect("create symlink");
    }
    #[cfg(windows)]
    fn symlink_file(target: &Path, link: &Path) {
        std::os::windows::fs::symlink_file(target, link).expect("create symlink");
    }

    /// Round7 #24: a symlink committed inside the workspace that points at a
    /// file outside the workspace root passes `within_workspace`'s lexical
    /// check (the symlink's own path is inside the workspace) but must not
    /// let `read_file`/`write_file` actually reach the file it resolves to.
    #[rusty_tokio::test]
    async fn symlink_escaping_workspace_is_rejected_for_read_and_write() {
        let root = tmp("symlink");
        let outside = std::env::temp_dir().join(format!(
            "rk-builtins-symlink-outside-{}",
            std::process::id()
        ));
        std::fs::write(&outside, "leaked-secret").unwrap();
        let link = root.join("escape.txt");
        symlink_file(&outside, &link);

        let read_err = read_file_impl(root.clone(), json!({"path": "escape.txt"}))
            .await
            .expect_err("read through a workspace-escaping symlink must be rejected");
        assert!(
            matches!(read_err, ToolError::Policy(_)),
            "expected a policy error, got {read_err:?}"
        );

        let write_err = write_file_impl(
            root.clone(),
            json!({"path": "escape.txt", "content": "pwned"}),
        )
        .await
        .expect_err("write through a workspace-escaping symlink must be rejected");
        assert!(
            matches!(write_err, ToolError::Policy(_)),
            "expected a policy error, got {write_err:?}"
        );

        // The outside file must be untouched by the rejected write.
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "leaked-secret");

        let _ = std::fs::remove_file(&outside);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[rusty_tokio::test]
    async fn write_then_read_round_trips_and_creates_dirs() {
        let root = tmp("write");
        write_file_impl(
            root.clone(),
            json!({"path": "sub/dir/a.txt", "content": "hello"}),
        )
        .await
        .unwrap();
        let got = read_file_impl(root.clone(), json!({"path": "sub/dir/a.txt"}))
            .await
            .unwrap();
        assert_eq!(got, "hello");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[rusty_tokio::test]
    async fn edit_file_requires_a_unique_match() {
        let root = tmp("edit");
        write_file_impl(
            root.clone(),
            json!({"path": "f.txt", "content": "a X b X c"}),
        )
        .await
        .unwrap();
        // Two matches ⇒ rejected.
        let amb = edit_file_impl(
            root.clone(),
            json!({"path": "f.txt", "old_string": "X", "new_string": "Y"}),
        )
        .await;
        assert!(amb.is_err());
        // Unique match ⇒ replaced.
        edit_file_impl(
            root.clone(),
            json!({"path": "f.txt", "old_string": "a X", "new_string": "a Z"}),
        )
        .await
        .unwrap();
        let got = read_file_impl(root.clone(), json!({"path": "f.txt"}))
            .await
            .unwrap();
        assert_eq!(got, "a Z b X c");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[rusty_tokio::test]
    async fn bash_timeout_kills_the_command() {
        let root = tmp("bash-timeout");
        let exec: Arc<dyn ToolExecutor> = Arc::new(LocalExecutor);
        let err = bash_impl(
            exec,
            root.clone(),
            Arc::new(BashStream::default()),
            json!({"command": "sleep 1; touch survived", "timeout_ms": 150}),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, ToolError::Timeout));
        // Had the shell lived on, it would touch the marker after its sleep.
        rusty_tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        assert!(
            !root.join("survived").exists(),
            "timed-out command kept running"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[rusty_tokio::test]
    async fn kill_and_reap_leaves_no_zombie() {
        let mut child = rusty_tokio::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let pid = child.id();
        kill_and_reap(&mut child, REAP_LIMIT).await;
        assert!(child.try_wait().unwrap().is_some(), "child not reaped");
        // Reaped means gone from the process table, not just signalled.
        #[cfg(target_os = "linux")]
        assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
        let _ = pid;
    }

    #[cfg(target_os = "linux")]
    #[rusty_tokio::test]
    async fn expired_reap_hands_the_child_to_the_drop_reaper() {
        let mut child = rusty_tokio::process::Command::new("sleep")
            .arg("30")
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let proc_dir = std::path::PathBuf::from(format!("/proc/{}", child.id()));
        // The expiry path with an unreaped handle, deterministically: the child
        // is alive, so a zero-limit wait must return `None` (nothing killed it
        // yet, so `try_wait` cannot race an exit), and the caller then drops it
        // exactly as `bash_impl` does.
        assert!(wait_within(&mut child, std::time::Duration::ZERO)
            .await
            .unwrap()
            .is_none());
        drop(child);
        for _ in 0..200 {
            if !proc_dir.exists() {
                return;
            }
            rusty_tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        panic!("dropped child was never reaped");
    }

    #[rusty_tokio::test]
    async fn bash_runs_and_surfaces_nonzero_exit_as_data() {
        let root = tmp("bash");
        let exec: Arc<dyn ToolExecutor> = Arc::new(LocalExecutor);
        let stream = Arc::new(BashStream::default());
        let ok = bash_impl(
            exec.clone(),
            root.clone(),
            stream.clone(),
            json!({"command": "echo hello"}),
        )
        .await
        .unwrap();
        assert_eq!(ok, "hello");
        // Non-zero exit is surfaced (Ok), not a tool error.
        let nonzero = bash_impl(exec, root.clone(), stream, json!({"command": "exit 3"}))
            .await
            .unwrap();
        assert!(nonzero.starts_with("[exit 3]"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[rusty_tokio::test]
    async fn bash_streams_chunks_to_the_sink() {
        let root = tmp("bash-stream");
        let exec: Arc<dyn ToolExecutor> = Arc::new(LocalExecutor);
        let stream = Arc::new(BashStream::default());
        let (tx, mut rx) = rusty_tokio::sync::mpsc::unbounded_channel::<String>();
        stream.set(Some(tx));

        let out = bash_impl(
            exec,
            root.clone(),
            stream.clone(),
            json!({"command": "echo streamed"}),
        )
        .await
        .unwrap();
        // The full output is still returned for the ToolOutcome…
        assert_eq!(out, "streamed");
        // …and the same text was streamed live to the sink.
        stream.set(None); // drop the sender so the channel closes
        let mut live = String::new();
        while let Some(chunk) = rx.recv().await {
            live.push_str(&chunk);
        }
        assert!(live.contains("streamed"), "live chunks: {live:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[rusty_tokio::test]
    async fn bash_propagates_executor_failure_closed() {
        // A `ToolExecutor` that can't establish isolation makes `bash` fail
        // closed — the command body never runs (ADR-0030).
        struct FailClosed;
        impl ToolExecutor for FailClosed {
            fn build(
                &self,
                _cmd: &str,
                _ws: &Path,
            ) -> Result<rusty_tokio::process::Command, ToolError> {
                Err(ToolError::Sandbox("no launcher".into()))
            }
            fn profile(&self) -> &'static str {
                "sandboxed"
            }
        }
        let root = tmp("bash-sandbox");
        let exec: Arc<dyn ToolExecutor> = Arc::new(FailClosed);
        let stream = Arc::new(BashStream::default());
        let err = bash_impl(exec, root.clone(), stream, json!({"command": "echo hi"}))
            .await
            .expect_err("must fail closed");
        assert!(matches!(err, ToolError::Sandbox(_)));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[rusty_tokio::test]
    async fn glob_and_grep_find_content() {
        let root = tmp("glob");
        write_file_impl(
            root.clone(),
            json!({"path": "src/a.rs", "content": "fn main() {}\nlet x = 1;"}),
        )
        .await
        .unwrap();
        write_file_impl(
            root.clone(),
            json!({"path": "src/b.rs", "content": "fn helper() {}"}),
        )
        .await
        .unwrap();

        let globbed = glob_impl(root.clone(), json!({"pattern": "src/*.rs"}))
            .await
            .unwrap();
        assert!(globbed.contains("src/a.rs") && globbed.contains("src/b.rs"));

        let grepped = grep_impl(root.clone(), json!({"pattern": "fn \\w+", "path": ""}))
            .await
            .unwrap();
        assert!(grepped.contains("src/a.rs:1: fn main"));
        assert!(grepped.contains("src/b.rs:1: fn helper"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
