//! The jail's PID namespace (LEL #1412; 726-sandbox-design.md §9 step 1).
//!
//! [`crate::ns::isolate`] unshares the PID namespace, which only the next
//! child enters. [`split`] then makes three processes:
//!
//! - the **launcher**, outside the namespace, which waits for the init and
//!   exits with its status, so the mux sees the agent's exit as before;
//! - the **init**, PID 1 inside, which starts the agent, reaps every orphan
//!   the agent leaves, and exits with the agent's status. When it exits the
//!   kernel kills everything left in the namespace;
//! - the **agent**, PID 2, the only one that returns from [`split`].
//!
//! The mux signals a block's whole process group (C76), and so does the
//! pty for a Ctrl-C or a hang-up. The launcher and the init ignore those
//! signals, so they reach the agent alone: orch's `term` still gives it its
//! grace period, and a Ctrl-C at takeover interrupts the agent, not what
//! keeps it running. The agent sets them back to the default before it
//! execs, since an ignored signal stays ignored across `exec`. `SIGKILL`
//! can't be ignored; the init dies with the launcher (`PR_SET_PDEATHSIG`,
//! plus a socketpair for a launcher that died before that was set), and
//! orch's `cgroup.kill` ends all three.

use std::io::{ErrorKind, Read};
use std::os::unix::net::UnixStream;

use crate::spec::Net;
use rusty_libc::signal::{SIGHUP, SIGINT, SIGKILL, SIGQUIT, SIGTERM, SIGTSTP, SIG_DFL, SIG_IGN};
use rusty_libc::wait::{waitpid, wexitstatus, wifexited, wifsignaled, wtermsig};

/// The signals the mux or the pty send the block's whole process group
/// that would otherwise end or stop the launcher.
const GROUP: [i32; 5] = [SIGHUP, SIGINT, SIGQUIT, SIGTERM, SIGTSTP];

/// With `net` (and the forwarder's socketpair end, from
/// [`crate::net::spawn`]), the init moves into the jail's network namespace
/// first and hands its listener to the forwarder.
///
/// Returns in the agent only. The launcher and the init exit here with the
/// agent's status: its exit code, or 128 plus the signal that killed it.
///
/// # Errors
/// A fork, or a signal setting, failed before the agent was started.
pub fn split(net: Option<(Net, UnixStream)>) -> Result<(), String> {
    set_group(SIG_IGN)?;
    let (launcher, init_end) =
        UnixStream::pair().map_err(|e| format!("pairing with the jail's init: {e}"))?;
    let init = fork("the jail's init")?;
    if init != 0 {
        // `launcher` stays open until this process exits.
        drop((init_end, net));
        std::process::exit(wait_for(init));
    }
    drop(launcher);
    tie_to_launcher(&init_end)?;
    drop(init_end);
    if let Some((net, to_forwarder)) = net {
        crate::net::enter(net.listen, &to_forwarder)?;
    }
    let agent = fork("the agent")?;
    if agent != 0 {
        std::process::exit(reap_until(agent));
    }
    set_group(SIG_DFL)
}

/// Makes the init die with the launcher, whatever ends it.
/// `PR_SET_PDEATHSIG` covers a launcher that dies from now on; a launcher
/// that died before it was set is caught by [`launcher_alive`].
fn tie_to_launcher(ours: &UnixStream) -> Result<(), String> {
    rusty_libc::process::set_pdeathsig(SIGKILL).map_err(|e| {
        format!(
            "tying the init to the launcher: {}",
            std::io::Error::from(e)
        )
    })?;
    launcher_alive(ours)
}

/// Whether the far end of `ours` is still open. The launcher never writes
/// to it, so end-of-file means it has exited. (A `getppid` check can't
/// tell: the init's parent is outside its PID namespace, so it reads 0.)
fn launcher_alive(ours: &UnixStream) -> Result<(), String> {
    ours.set_nonblocking(true)
        .map_err(|e| format!("checking the launcher: {e}"))?;
    match (&*ours).read(&mut [0u8; 1]) {
        Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(()),
        Err(e) => Err(format!("checking the launcher: {e}")),
        Ok(_) => Err("the launcher is gone".to_owned()),
    }
}

/// Makes the calling process ignore the block's group signals, as the
/// launcher and the init do.
///
/// # Errors
/// A signal setting failed.
pub fn ignore_group_signals() -> Result<(), String> {
    set_group(SIG_IGN)
}

/// Sets every [`GROUP`] signal's handler to `handler`.
fn set_group(handler: rusty_libc::signal::Sighandler) -> Result<(), String> {
    for sig in GROUP {
        // SAFETY: SIG_IGN and SIG_DFL install no code to run.
        unsafe { rusty_libc::signal::signal(sig, handler) }
            .map_err(|e| format!("setting signal {sig}: {}", std::io::Error::from(e)))?;
    }
    Ok(())
}

fn fork(what: &str) -> Result<i32, String> {
    // SAFETY: lel-jail is single-threaded, so no lock is held at the fork.
    unsafe { rusty_libc::process::fork() }
        .map_err(|e| format!("starting {what}: {}", std::io::Error::from(e)))
}

/// Waits for `pid` and returns its status as an exit code.
fn wait_for(pid: i32) -> i32 {
    loop {
        match waitpid(pid, 0) {
            Ok((_, status)) => return exit_code(status),
            Err(e) if e == rusty_libc::arch::Errno::EINTR => continue,
            Err(_) => return 125,
        }
    }
}

/// Reaps every child until `agent` ends, and returns its status.
fn reap_until(agent: i32) -> i32 {
    loop {
        match waitpid(-1, 0) {
            Ok((pid, status)) if pid == agent => return exit_code(status),
            Ok(_) => continue,
            Err(e) if e == rusty_libc::arch::Errno::EINTR => continue,
            Err(_) => return 125,
        }
    }
}

/// A wait status as a shell would report it.
fn exit_code(status: i32) -> i32 {
    if wifexited(status) {
        wexitstatus(status)
    } else if wifsignaled(status) {
        128 + wtermsig(status)
    } else {
        125
    }
}

#[cfg(test)]
mod tests {
    use super::{exit_code, launcher_alive};
    use std::os::unix::net::UnixStream;

    #[test]
    fn the_init_goes_on_only_while_the_launcher_holds_its_end() {
        let (launcher, init) = UnixStream::pair().unwrap();
        assert_eq!(launcher_alive(&init), Ok(()));
        drop(launcher);
        assert_eq!(
            launcher_alive(&init),
            Err("the launcher is gone".to_owned())
        );
    }

    #[test]
    fn statuses_read_as_a_shell_reports_them() {
        assert_eq!(exit_code(0), 0);
        assert_eq!(exit_code(3 << 8), 3, "exited 3");
        assert_eq!(exit_code(9), 137, "killed by SIGKILL");
        assert_eq!(exit_code(2), 130, "killed by SIGINT");
    }
}
