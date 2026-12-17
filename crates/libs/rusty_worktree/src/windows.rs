//! Only the short-lived re-execution joins the job, never the application.
use super::AdminLock;
use std::process::Command;
use std::sync::OnceLock;

const SWITCH: &str = "__rusty_worktree_supervisor";
static HOST: OnceLock<()> = OnceLock::new();

/// Call first in a Windows consumer's main, before parsing user arguments.
/// Normal invocations register this executable. Only a supervisor invocation
/// consumes the inherited transaction handle and exits with Git's status.
#[doc(hidden)]
pub fn dispatch_windows_supervisor() {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new(SWITCH)) {
        HOST.get_or_init(|| ());
        return;
    }
    match supervise() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("worktree supervisor: {e}");
            std::process::exit(125);
        }
    }
}

pub(super) fn command(guard: &AdminLock) -> Result<Command, String> {
    let mut exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if HOST.get().is_none() {
        // libtest provides its own main. Only Cargo test harnesses under
        // deps/ use the test host. Registered applications always re-exec.
        let dir = exe
            .parent()
            .filter(|p| p.ends_with("deps"))
            .and_then(|p| p.parent())
            .ok_or("Windows worktree dispatcher not registered")?;
        exe = dir.join("rusty-worktree-supervisor.exe");
        if !exe.is_file() {
            return Err("missing Cargo worktree test host".into());
        }
    }
    let mut command = Command::new(exe);
    command
        .arg(SWITCH)
        .stdin(guard.0.try_clone().map_err(|e| e.to_string())?);
    Ok(command)
}

#[allow(unsafe_code)]
fn supervise() -> Result<i32, Box<dyn std::error::Error>> {
    use rusty_win32::{handle, job};
    use std::io::{self, Write};
    use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::Stdio;

    let stdin = io::stdin();
    let record = std::fs::File::from(stdin.as_handle().try_clone_to_owned()?);
    if record.metadata()?.len() != 1 {
        return Err("missing pending Git transaction".into());
    }
    // SAFETY: stdin is the inherited guard handle. The fresh, anonymous
    // job is owned here; -1 is the current-process pseudo-handle. Assign
    // before spawning so even Git's first instruction is inside the job.
    let group = unsafe {
        handle::set_inheritable(stdin.as_raw_handle(), false)?;
        let group = OwnedHandle::from_raw_handle(job::create()?);
        job::assign(group.as_raw_handle(), -1isize as handle::RawHandle)?;
        group
    };
    let output = Command::new("git")
        .args(std::env::args_os().skip(2))
        .stdin(Stdio::null())
        .output()?;
    loop {
        // SAFETY: group owns the live job. Breakaway is disabled by default.
        match unsafe { job::accounting(group.as_raw_handle())? }.active_processes {
            1 => break, // only this supervisor remains
            0 => return Err("lost supervisor membership".into()),
            _ => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }
    let code = output.status.code().ok_or("missing Git exit status")?;
    if !(0..=255).contains(&code) {
        return Err("abnormal Git termination".into());
    }
    // Publish before attempting to write to a possibly dead host.
    record.set_len(if code == 0 { 3 } else { 2 })?;
    io::stdout().write_all(&output.stdout)?;
    io::stderr().write_all(&output.stderr)?;
    Ok(code)
}
