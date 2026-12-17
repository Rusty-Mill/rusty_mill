//! Only the dedicated pre-exec child becomes a subreaper. The host may
//! have unrelated children and must never reap them or change its signals.
#![allow(unsafe_code)]
use rusty_libc::{fd, process, signal, wait, Errno};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

pub(super) fn supervise(command: &mut Command, guard: &File) -> Result<(), String> {
    let lock = guard.as_raw_fd();
    if lock < 3 {
        return Err("missing standard descriptors".into());
    }
    command.stdin(Stdio::null());
    // SAFETY: the caller keeps the file open through output(). After fork
    // use only raw syscalls, no allocation, unwinding or host destructors.
    unsafe {
        command.pre_exec(move || match launch(lock) {
            Ok(()) => Ok(()),
            Err(e) => Err(std::io::Error::from_raw_os_error(e.0)),
        });
    }
    Ok(())
}

fn launch(lock: i32) -> Result<(), Errno> {
    const PR_SET_CHILD_SUBREAPER: i32 = 36;
    // SAFETY: prctl takes an integer flag, SIG_DFL is a valid disposition,
    // and only the inner child returns to Command's exec path.
    let git = unsafe {
        process::prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0)?;
        signal::signal(signal::SIGCHLD, signal::SIG_DFL)?;
        process::fork()?
    };
    if git == 0 {
        return Ok(());
    }
    // Retain just the same flock description. In particular close Command's
    // exec-error pipe now so the host can drain arbitrarily large Git output.
    let result = fd::dup2(lock, 0)
        .and_then(|_| fd::close_range(1, u32::MAX, 0))
        .and_then(|_| reap(git));
    process::exit_group(result.unwrap_or(125))
}

fn reap(git: i32) -> Result<i32, Errno> {
    let mut code = None;
    loop {
        // Linux __WALL includes clone children with nonstandard exit signals.
        const WALL: i32 = 0x4000_0000;
        match wait::waitpid(-1, WALL) {
            Ok((pid, status)) if pid == git && wait::wifexited(status) => {
                code = Some(wait::wexitstatus(status))
            }
            Ok(_) | Err(Errno::EINTR) => continue,
            Err(Errno::ECHILD) => break,
            Err(e) => return Err(e),
        }
    }
    // Orphans, even in a different session, are ours until ECHILD. A
    // signalled Git or an interrupted supervisor leaves the marker intact.
    let code = code.ok_or(Errno::ECHILD)?;
    fd::ftruncate(0, if code == 0 { 3 } else { 2 })?;
    Ok(code)
}
