//! The launcher process of a builder launch (#1635, hung-launcher kill,
//! Nano 2026-12-14): who it is, and stopping it when its launch was aborted.
//!
//! A pid alone is never trusted: the kernel reuses them. A launcher is its
//! pid and its start time (`/proc/<pid>/stat` field 22), and only a process
//! matching both is signalled. SIGTERM only: the launcher's own children and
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

/// The running process table.
pub struct Os;

impl Procs for Os {
    fn stop(&mut self, l: &Launcher) -> Result<Stopped, String> {
        let me = rusty_libc::process::getpid();
        let pid = i32::try_from(l.pid).map_err(|_| "pid out of range".to_owned())?;
        if pid <= 1 || pid == me || start_of(l.pid) != Some(l.start) {
            return Ok(Stopped::Gone);
        }
        rusty_libc::process::kill(pid, rusty_libc::signal::SIGTERM)
            .map(|()| Stopped::Signalled)
            .map_err(|e| format!("kill {pid}: {e:?}"))
    }
}

/// This process as a launcher of `(claim, n)`; `None` when its start time cannot be read.
pub fn this(claim: MsgId, n: u32) -> Option<Launcher> {
    let pid = u32::try_from(rusty_libc::process::getpid()).ok()?;
    Some(Launcher {
        claim,
        n,
        pid,
        start: start_of(pid)?,
    })
}

fn start_of(pid: u32) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_start(&text)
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
        assert_eq!(start_of(l.pid), Some(l.start));
    }

    #[test]
    fn a_reused_pid_or_a_stale_start_is_gone_and_never_signalled() {
        let mut l = this(MsgId(1), 1).expect("readable");
        l.start += 1;
        assert_eq!(Os.stop(&l), Ok(Stopped::Gone));
        // Never the caller itself, even with a matching start.
        let me = this(MsgId(1), 1).expect("readable");
        assert_eq!(Os.stop(&me), Ok(Stopped::Gone));
    }
}
