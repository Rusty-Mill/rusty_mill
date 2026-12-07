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
//!
//! One hang-up is not a group signal: when the pty's master closes, the
//! kernel sends `SIGHUP` to the session leader alone. That used to be the
//! agent and is now the launcher, so the launcher passes a hang-up the
//! kernel sent on to its process group, where only the agent acts on it.
//! A hang-up before the agent can act on it waits: the agent holds one end
//! of the launcher's socketpair until it execs, and the launcher passes the
//! hang-up on once that end closes.

use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::net::UnixStream;

use crate::spec::Net;
use rusty_libc::arch::Errno;
use rusty_libc::fd::{poll, PollFd, POLLIN};
use rusty_libc::signal::{
    sigmask, signalfd, sigprocmask, SFD_CLOEXEC, SIGCHLD, SIGHUP, SIGINT, SIGKILL, SIGQUIT,
    SIGTERM, SIGTSTP, SIG_BLOCK, SIG_DFL, SIG_IGN, SIG_SETMASK,
};
use rusty_libc::wait::{waitpid, wexitstatus, wifexited, wifsignaled, wtermsig, WNOHANG};

/// The signals the mux or the pty send the block's whole process group
/// that would otherwise end or stop the launcher.
const GROUP: [i32; 5] = [SIGHUP, SIGINT, SIGQUIT, SIGTERM, SIGTSTP];

/// [`GROUP`] but `SIGHUP`, which the launcher blocks instead: an ignored
/// signal is discarded when it is sent, so a hang-up would be lost.
const LAUNCHER_IGNORES: [i32; 4] = [SIGINT, SIGQUIT, SIGTERM, SIGTSTP];

/// `si_code` of a signal the kernel sent itself, such as a terminal's
/// hang-up to its session leader; `kill` gives `SI_USER` (0) instead.
const SI_KERNEL: i32 = 0x80;

/// The init moves into the jail's own network namespace first. With `net`
/// (and the forwarder's socketpair end, from [`crate::net::spawn`]) it hands
/// its listener to the forwarder; without, the namespace's loopback is all
/// there is (D322 item 6).
///
/// Returns in the agent only. The launcher and the init exit here with the
/// agent's status: its exit code, or 128 plus the signal that killed it.
///
/// # Errors
/// A fork, or a signal setting, failed before the agent was started.
pub fn split(net: Option<(Net, UnixStream)>) -> Result<(), String> {
    // Blocked before the fork so the launcher can't miss the init's exit or
    // a hang-up; the init restores the mask, so the agent inherits none of
    // this. A hang-up before this point ends the launcher, and the jail with
    // it, before anything has started.
    let watched = sigmask(SIGHUP) | sigmask(SIGCHLD);
    let mask = sigprocmask(SIG_BLOCK, watched).map_err(errno("blocking signals"))?;
    // Made before the init exists, so a launcher that can't watch for the
    // init's exit or a hang-up fails before anything has started.
    let signals = watcher(watched)?;
    set_signals(&LAUNCHER_IGNORES, SIG_IGN)?;
    let (launcher, init_end) =
        UnixStream::pair().map_err(|e| format!("pairing with the jail's init: {e}"))?;
    let init = fork("the jail's init")?;
    if init != 0 {
        // `launcher` stays open until this process exits.
        drop((init_end, net));
        std::process::exit(supervise(init, &signals, &launcher));
    }
    drop(signals);
    set_group(SIG_IGN)?;
    sigprocmask(SIG_SETMASK, mask).map_err(errno("restoring the signal mask"))?;
    drop(launcher);
    tie_to_launcher(&init_end)?;
    match net {
        Some((net, to_forwarder)) => crate::net::enter(net.listen, &to_forwarder)?,
        None => crate::net::isolate()?,
    }
    let agent = fork("the agent")?;
    if agent != 0 {
        drop(init_end);
        std::process::exit(reap_until(agent));
    }
    set_group(SIG_DFL)?;
    // The agent's copy closes when it execs (close-on-exec), which tells
    // the launcher a hang-up now reaches a process that acts on it.
    let _ = init_end.into_raw_fd();
    Ok(())
}

/// A signalfd for the `watched` signals, which must already be blocked so
/// they queue for it.
fn watcher(watched: u64) -> Result<OwnedFd, String> {
    let fd = signalfd(-1, watched, SFD_CLOEXEC).map_err(errno("watching for signals"))?;
    // SAFETY: the kernel just returned `fd`, and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// The launcher's life: waits for the init and returns its status, passing
/// on the terminal's hang-up. If watching breaks, it fails closed: a hang-up
/// could no longer reach the agent, so it ends the jail ([`end_jail`]).
fn supervise(init: i32, signals: &OwnedFd, agent: &UnixStream) -> i32 {
    watch(init, signals, agent).unwrap_or_else(|e| {
        eprintln!("lel-jail: {e}; ending the jail");
        end_jail(init)
    })
}

/// Kills the init, which takes everything in its PID namespace with it,
/// reaps it and returns 125. `SIGKILL` can't be caught or ignored, so the
/// wait is bounded. An init already gone (`ESRCH`) is reaped the same way.
fn end_jail(init: i32) -> i32 {
    if let Err(e) = rusty_libc::process::kill(init, SIGKILL) {
        if e != Errno::ESRCH {
            eprintln!("lel-jail: killing the init: {}", std::io::Error::from(e));
        }
    }
    wait_for(init);
    125
}

/// `signals` is the [`watcher`]; `agent` reads end-of-file once the agent
/// has exec'd (or every holder of its far end is gone).
fn watch(init: i32, signals: &OwnedFd, agent: &UnixStream) -> Result<i32, String> {
    let mut fds = [
        PollFd {
            fd: signals.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: agent.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        },
    ];
    let mut hang_up = HangUp::default();
    loop {
        if let Some(code) = exited(init)? {
            return Ok(code);
        }
        match poll(&mut fds, -1) {
            Ok(_) => {}
            Err(e) if e == Errno::EINTR => continue,
            Err(e) => return Err(format!("waiting for signals: {}", std::io::Error::from(e))),
        }
        // Nothing is ever written to `agent`, so any event is its close.
        if fds[1].revents != 0 {
            fds[1].fd = -1;
            if hang_up.agent_ready() {
                pass_on_hang_up()?;
            }
        }
        if fds[0].revents & POLLIN != 0 {
            let (signo, code) = next_signal(signals)?;
            if is_hangup(signo, code) && hang_up.arrived() {
                pass_on_hang_up()?;
            }
        }
    }
}

/// Sends `SIGHUP` to the launcher's process group. The launcher's own copy
/// comes back as `SI_USER` and is dropped; the init ignores it.
fn pass_on_hang_up() -> Result<(), String> {
    rusty_libc::process::kill(0, SIGHUP).map_err(errno("passing on the hang-up"))
}

/// When to pass the terminal's hang-up on: not before the agent has
/// exec'd with its signals back at their defaults, or it would be lost.
#[derive(Debug, Default)]
struct HangUp {
    ready: bool,
    pending: bool,
}

impl HangUp {
    /// The kernel hung up the terminal: whether to pass it on now.
    fn arrived(&mut self) -> bool {
        self.pending = !self.ready;
        self.ready
    }

    /// The agent can act on a hang-up now: whether one was waiting.
    fn agent_ready(&mut self) -> bool {
        self.ready = true;
        std::mem::take(&mut self.pending)
    }
}

/// The init's status once it has exited.
fn exited(init: i32) -> Result<Option<i32>, String> {
    match waitpid(init, WNOHANG) {
        Ok((0, _)) => Ok(None),
        Ok((_, status)) => Ok(Some(exit_code(status))),
        Err(e) if e == Errno::EINTR => Ok(None),
        Err(e) => Err(format!("waiting for the init: {}", std::io::Error::from(e))),
    }
}

/// The next signal's number and `si_code`, from a blocking signalfd.
fn next_signal(fd: &OwnedFd) -> Result<(u32, i32), String> {
    let mut info = [0u8; 128];
    loop {
        match rusty_libc::fd::read(fd.as_raw_fd(), &mut info) {
            Ok(128) => break,
            Ok(n) => return Err(format!("a signalfd read of {n} bytes")),
            Err(e) if e == Errno::EINTR => continue,
            Err(e) => return Err(format!("reading signals: {}", std::io::Error::from(e))),
        }
    }
    let word = |at: usize| [info[at], info[at + 1], info[at + 2], info[at + 3]];
    // `ssi_signo` and `ssi_code` of `struct signalfd_siginfo`.
    Ok((u32::from_ne_bytes(word(0)), i32::from_ne_bytes(word(8))))
}

/// Whether a signal is the terminal's hang-up: `SIGHUP` from the kernel,
/// not one a process sent the group, which reaches the agent already.
fn is_hangup(signo: u32, code: i32) -> bool {
    signo == SIGHUP.unsigned_abs() && code == SI_KERNEL
}

/// Maps an errno to an error with `what` for context.
fn errno(what: &'static str) -> impl Fn(Errno) -> String {
    move |e| format!("{what}: {}", std::io::Error::from(e))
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
/// init does.
///
/// # Errors
/// A signal setting failed.
pub fn ignore_group_signals() -> Result<(), String> {
    set_group(SIG_IGN)
}

/// Sets every [`GROUP`] signal's handler to `handler`.
fn set_group(handler: rusty_libc::signal::Sighandler) -> Result<(), String> {
    set_signals(&GROUP, handler)
}

/// Sets each of `signals`' handler to `handler`.
fn set_signals(signals: &[i32], handler: rusty_libc::signal::Sighandler) -> Result<(), String> {
    for &sig in signals {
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
    use super::{exit_code, is_hangup, launcher_alive, supervise, HangUp, SI_KERNEL};
    use rusty_libc::signal::{SIGCHLD, SIGHUP};
    use std::io::Write;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Command;

    #[test]
    #[allow(clippy::zombie_processes, reason = "`supervise` reaps it")]
    fn a_launcher_that_loses_its_signal_watch_ends_the_jail() {
        // A stand-in init that would outlive the test, and a "signalfd"
        // whose read is short, as a broken watch would be.
        let init = Command::new("sleep").arg("30").spawn().expect("sleep");
        let pid = i32::try_from(init.id()).expect("pid");
        let (signals, mut feed) = UnixStream::pair().expect("pair");
        feed.write_all(b"x").expect("feed");
        let (agent, _held) = UnixStream::pair().expect("pair");

        let code = supervise(pid, &OwnedFd::from(signals), &agent);

        assert_eq!(code, 125, "losing supervision is a failed launch");
        let gone = rusty_libc::process::kill(pid, 0);
        assert_eq!(
            gone,
            Err(rusty_libc::arch::Errno::ESRCH),
            "the init was killed and reaped"
        );
    }

    #[test]
    fn only_the_kernels_hang_up_is_passed_on() {
        assert!(
            is_hangup(SIGHUP as u32, SI_KERNEL),
            "the terminal's hang-up"
        );
        assert!(
            !is_hangup(SIGHUP as u32, 0),
            "a group SIGHUP already reaches the agent"
        );
        assert!(!is_hangup(SIGCHLD as u32, SI_KERNEL), "not a hang-up");
    }

    #[test]
    fn a_hang_up_waits_for_the_agent_and_is_passed_on_once() {
        let mut early = HangUp::default();
        assert!(!early.arrived(), "no agent to act on it yet");
        assert!(early.agent_ready(), "passed on once the agent can");
        assert!(early.arrived(), "later ones go straight on");

        let mut none = HangUp::default();
        assert!(!none.agent_ready(), "nothing waited");
        assert!(none.arrived());
    }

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
