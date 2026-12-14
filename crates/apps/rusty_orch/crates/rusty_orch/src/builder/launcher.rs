//! The launcher process of a builder launch (#1635, hung-launcher kill,
//! Nano 2026-12-14): who it is, and stopping it when its launch was aborted.
//!
//! A pid alone is never trusted: the kernel reuses them. A launcher is its
//! pid, its start time (`/proc/<pid>/stat` field 22) and the boot id the
//! ticks count from. The process is opened as a pidfd first, then checked,
//! then signalled through that same fd, so a pid reused between the check
//! and the signal is never hit. SIGTERM only: the launcher's own children and
//! slot go with it, and a launcher that survives is still stopped by the
//! fence at its next save.

use orch_store::Launcher;
use rusty_bbp::MsgId;

/// What stopping a recorded launcher did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// Nothing runs under that pid and start time (it ended, or the pid was reused).
    Gone,
    /// SIGTERM was sent.
    Signalled,
}

/// Stops a recorded launcher: the real one signals a process, a test double records the call.
pub trait Procs {
    /// # Errors
    /// When the process exists and matches but cannot be signalled.
    fn stop(&mut self, l: &Launcher) -> Result<Stopped, String>;
}

/// What the stop reads and does to the system: the real one, or a double in a
/// test that makes a read fail without needing a broken `/proc`.
trait Sys {
    fn boot(&self) -> Result<String, String>;
    fn open(&self, pid: i32) -> Result<i32, rusty_libc::Errno>;
    fn start(&self, pid: u32) -> Result<Start, String>;
    fn term(&self, fd: i32) -> Result<(), rusty_libc::Errno>;
    fn close(&self, fd: i32);
}

struct Real;

impl Sys for Real {
    fn boot(&self) -> Result<String, String> {
        boot()
    }
    fn open(&self, pid: i32) -> Result<i32, rusty_libc::Errno> {
        rusty_libc::process::pidfd_open(pid, 0)
    }
    fn start(&self, pid: u32) -> Result<Start, String> {
        start_of(pid)
    }
    fn term(&self, fd: i32) -> Result<(), rusty_libc::Errno> {
        rusty_libc::process::pidfd_send_signal(fd, rusty_libc::signal::SIGTERM)
    }
    fn close(&self, fd: i32) {
        let _ = rusty_libc::fd::close(fd);
    }
}

/// The running process table.
pub struct Os;

impl Procs for Os {
    fn stop(&mut self, l: &Launcher) -> Result<Stopped, String> {
        stop_with(&Real, rusty_libc::process::getpid(), l)
    }
}

fn stop_with(sys: &dyn Sys, me: i32, l: &Launcher) -> Result<Stopped, String> {
    let pid = i32::try_from(l.pid).map_err(|_| "pid out of range".to_owned())?;
    if !candidate(l, me) {
        return Ok(Stopped::Gone);
    }
    // An unreadable boot id is unknown, not a mismatch: keep the record.
    if sys.boot()? != l.boot {
        return Ok(Stopped::Gone);
    }
    // Open first: the fd names the process that holds the pid now, and
    // keeps naming it if it exits. Only then is the identity checked.
    // No such process is the one answer that means gone; any other
    // failure leaves it unknown, so it is reported, never read as gone.
    let fd = match sys.open(pid) {
        Ok(fd) => fd,
        Err(rusty_libc::Errno::ESRCH) => return Ok(Stopped::Gone),
        Err(e) => return Err(format!("pidfd_open {pid}: {e:?}")),
    };
    let sent = match sys.start(l.pid) {
        Ok(Start::At(t)) if t == l.start => sys
            .term(fd)
            .map(|()| Stopped::Signalled)
            .map_err(|e| format!("kill {pid}: {e:?}")),
        // A different start time, or no /proc entry: not the launcher.
        Ok(_) => Ok(Stopped::Gone),
        Err(e) => Err(e),
    };
    sys.close(fd);
    sent
}

/// Whether `l` names a real pid that is not init or the caller. Pure, so each
/// refusal is tested alone.
fn candidate(l: &Launcher, me: i32) -> bool {
    i32::try_from(l.pid).is_ok_and(|p| p > 1 && p != me)
}

/// This process as a launcher of `(claim, n)`; `None` when its start time cannot be read.
pub fn this(claim: MsgId, n: u32) -> Option<Launcher> {
    let pid = u32::try_from(rusty_libc::process::getpid()).ok()?;
    Some(Launcher {
        claim,
        n,
        pid,
        start: match start_of(pid).ok()? {
            Start::At(t) => t,
            Start::Gone => return None,
        },
        boot: boot().ok()?,
    })
}

/// The boot id; an unreadable one is an error, never a guess.
fn boot() -> Result<String, String> {
    let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map_err(|e| format!("boot id: {e}"))?;
    Ok(id.trim().to_owned())
}

/// What `/proc/<pid>/stat` says about a process's start.
#[derive(Debug, PartialEq, Eq)]
enum Start {
    /// No such process entry.
    Gone,
    At(u64),
}

/// The start time of `pid`. Only a missing entry is "gone"; any other read
/// or parse failure is an error, so cleanup is retried, not dropped.
fn start_of(pid: u32) -> Result<Start, String> {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(text) => parse_start(&text)
            .map(Start::At)
            .ok_or_else(|| format!("stat of {pid} unparseable")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Start::Gone),
        Err(e) => Err(format!("stat of {pid}: {e}")),
    }
}

/// Field 22 of a `/proc/<pid>/stat` line. The command name (field 2) is in
/// parentheses and may hold spaces and parentheses, so count from the last `)`.
fn parse_start(stat: &str) -> Option<u64> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_time_survives_a_command_name_with_parentheses() {
        let line = "42 (a) b (c) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 777 20 21";
        assert_eq!(parse_start(line), Some(777));
        assert_eq!(parse_start("garbage"), None);
    }

    #[test]
    fn this_process_is_found_by_its_own_pid_and_start() {
        let l = this(MsgId(1), 1).expect("readable");
        assert_eq!(start_of(l.pid), Ok(Start::At(l.start)));
    }

    fn at(pid: u32) -> u64 {
        match start_of(pid) {
            Ok(Start::At(t)) => t,
            other => panic!("no start: {other:?}"),
        }
    }

    fn launcher(pid: u32, boot: &str) -> Launcher {
        Launcher {
            claim: MsgId(1),
            n: 1,
            pid,
            start: 5,
            boot: boot.to_owned(),
        }
    }

    #[test]
    fn each_pid_refusal_stands_alone() {
        assert!(candidate(&launcher(42, "b"), 7));
        assert!(!candidate(&launcher(7, "b"), 7), "the caller");
        assert!(!candidate(&launcher(1, "b"), 7), "init");
        assert!(!candidate(&launcher(0, "b"), 7), "pid 0");
        assert!(!candidate(&launcher(u32::MAX, "b"), 7), "range");
    }

    #[test]
    fn a_missing_stat_is_gone_and_any_other_failure_is_an_error() {
        assert_eq!(start_of(u32::MAX), Ok(Start::Gone));
        assert!(parse_start("no parenthesis").is_none());
    }

    #[test]
    fn a_live_process_with_a_stale_start_or_other_boot_is_left_running() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn");
        let mut l = Launcher {
            claim: MsgId(1),
            n: 1,
            pid: child.id(),
            start: at(child.id()) + 1,
            boot: boot().expect("boot"),
        };
        assert_eq!(Os.stop(&l), Ok(Stopped::Gone));
        l.start -= 1;
        l.boot = "another-boot".to_owned();
        assert_eq!(Os.stop(&l), Ok(Stopped::Gone));
        assert!(child.try_wait().expect("wait").is_none(), "still running");
        child.kill().expect("kill");
        child.wait().expect("reap");
    }

    #[test]
    fn a_process_that_is_gone_is_gone() {
        let mut child = std::process::Command::new("true").spawn().expect("spawn");
        let l = Launcher {
            claim: MsgId(1),
            n: 1,
            pid: child.id(),
            start: 1,
            boot: boot().expect("boot"),
        };
        child.wait().expect("reap");
        assert_eq!(Os.stop(&l), Ok(Stopped::Gone));
    }

    #[test]
    fn a_matching_child_is_signalled_through_its_pidfd() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn");
        let l = Launcher {
            claim: MsgId(1),
            n: 1,
            pid: child.id(),
            start: at(child.id()),
            boot: boot().expect("boot"),
        };
        assert_eq!(Os.stop(&l), Ok(Stopped::Signalled));
        let status = child.wait().expect("wait");
        assert!(!status.success());
    }

    /// A double whose reads and calls are scripted; counts signals and closes.
    struct Fake {
        boot: Result<String, String>,
        open: Result<i32, rusty_libc::Errno>,
        start: Result<Start, String>,
        signals: std::cell::Cell<u32>,
        closes: std::cell::Cell<u32>,
    }

    impl Fake {
        fn alive() -> Self {
            Fake {
                boot: Ok("b".into()),
                open: Ok(9),
                start: Ok(Start::At(5)),
                signals: 0.into(),
                closes: 0.into(),
            }
        }
    }

    impl Sys for Fake {
        fn boot(&self) -> Result<String, String> {
            self.boot.clone()
        }
        fn open(&self, _: i32) -> Result<i32, rusty_libc::Errno> {
            self.open
        }
        fn start(&self, _: u32) -> Result<Start, String> {
            match &self.start {
                Ok(Start::At(t)) => Ok(Start::At(*t)),
                Ok(Start::Gone) => Ok(Start::Gone),
                Err(e) => Err(e.clone()),
            }
        }
        fn term(&self, _: i32) -> Result<(), rusty_libc::Errno> {
            self.signals.set(self.signals.get() + 1);
            Ok(())
        }
        fn close(&self, _: i32) {
            self.closes.set(self.closes.get() + 1);
        }
    }

    #[test]
    fn a_matching_identity_is_signalled_once_and_its_handle_closed() {
        let f = Fake::alive();
        assert_eq!(stop_with(&f, 7, &launcher(42, "b")), Ok(Stopped::Signalled));
        assert_eq!((f.signals.get(), f.closes.get()), (1, 1));
    }

    #[test]
    fn an_unreadable_boot_id_is_an_error_and_nothing_is_signalled() {
        let f = Fake {
            boot: Err("denied".into()),
            ..Fake::alive()
        };
        assert!(stop_with(&f, 7, &launcher(42, "b")).is_err());
        assert_eq!(f.signals.get(), 0);
    }

    #[test]
    fn an_unreadable_stat_is_an_error_nothing_is_signalled_and_the_handle_closed() {
        let f = Fake {
            start: Err("EMFILE".into()),
            ..Fake::alive()
        };
        assert!(stop_with(&f, 7, &launcher(42, "b")).is_err());
        assert_eq!((f.signals.get(), f.closes.get()), (0, 1));
    }

    #[test]
    fn a_pidfd_failure_other_than_no_such_process_is_an_error() {
        let f = Fake {
            open: Err(rusty_libc::Errno::EPERM),
            ..Fake::alive()
        };
        assert!(stop_with(&f, 7, &launcher(42, "b")).is_err());
        assert_eq!(f.signals.get(), 0);
    }

    #[test]
    fn only_positive_absence_or_mismatch_is_gone_and_none_signals() {
        let none = |f: &Fake| {
            assert_eq!(stop_with(f, 7, &launcher(42, "b")), Ok(Stopped::Gone));
            assert_eq!(f.signals.get(), 0);
        };
        none(&Fake {
            open: Err(rusty_libc::Errno::ESRCH),
            ..Fake::alive()
        });
        none(&Fake {
            start: Ok(Start::Gone),
            ..Fake::alive()
        });
        none(&Fake {
            start: Ok(Start::At(6)),
            ..Fake::alive()
        });
        none(&Fake {
            boot: Ok("other".into()),
            ..Fake::alive()
        });
    }
}
