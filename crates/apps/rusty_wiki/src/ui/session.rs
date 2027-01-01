//! A running `mount`: its output, and the closing of its input to unmount.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

/// How long output is still awaited after the exit. A program the mount started
/// may hold the pipes open long after.
const DRAIN: Duration = Duration::from_secs(2);
/// The most lines one poll takes, so a chatty child cannot hold the window.
const BATCH: usize = 1000;

pub struct Session {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
    exited: Option<(ExitStatus, Instant)>,
}

/// Sends each line of `from`, however it is encoded, until it ends.
fn forward(from: impl Read + Send + 'static, to: Sender<String>) {
    std::thread::spawn(move || {
        for line in BufReader::new(from).split(b'\n') {
            let Ok(line) = line else { return };
            let text = String::from_utf8_lossy(&line).trim_end().to_owned();
            if to.send(text).is_err() {
                return;
            }
        }
    });
}

impl Session {
    pub fn start(program: &Path, args: &[OsString]) -> std::io::Result<Self> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (send, lines) = mpsc::channel();
        if let Some(out) = child.stdout.take() {
            forward(out, send.clone());
        }
        if let Some(errors) = child.stderr.take() {
            forward(errors, send);
        }
        let input = child.stdin.take();
        Ok(Self {
            child,
            input,
            lines,
            exited: None,
        })
    }

    /// Asks it to unmount: `mount` waits for its input to end.
    pub fn stop(&mut self) {
        self.input = None;
    }

    pub fn stopping(&self) -> bool {
        self.input.is_none()
    }

    /// The lines written since the last call, and the exit status once it has
    /// ended and its output has closed or had [`DRAIN`] to. Never blocks.
    pub fn poll(&mut self) -> (Vec<String>, Option<ExitStatus>) {
        if self.exited.is_none() {
            let status = self.child.try_wait().ok().flatten();
            self.exited = status.map(|status| (status, Instant::now()));
        }
        let mut lines = Vec::new();
        let mut closed = false;
        while lines.len() < BATCH {
            match self.lines.try_recv() {
                Ok(line) => lines.push(line),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    closed = true;
                    break;
                }
            }
        }
        let ended = self
            .exited
            .filter(|(_, at)| closed || at.elapsed() >= DRAIN)
            .map(|(status, _)| status);
        (lines, ended)
    }

    /// Asks it to unmount and waits up to `wait`. True only if it exited
    /// successfully; it is never killed, as a writable mount may be saving.
    pub fn finish(&mut self, wait: Duration) -> bool {
        self.stop();
        let until = Instant::now() + wait;
        loop {
            if let (_, Some(status)) = self.poll() {
                return status.success();
            }
            if Instant::now() >= until {
                return self.exited.is_some_and(|(status, _)| status.success());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The stand-in for `mount` is a shell script, one per platform.
#[cfg(test)]
mod tests {
    use super::*;

    fn run(unix: &str, windows: &str) -> Session {
        let (shell, flag, script) = match cfg!(windows) {
            true => ("cmd", "/C", windows),
            false => ("sh", "-c", unix),
        };
        let args = [flag.into(), script.into()];
        Session::start(Path::new(shell), &args).expect("start")
    }

    fn until_ended(session: &mut Session) -> (Vec<String>, ExitStatus) {
        let mut all = Vec::new();
        for _ in 0..1000 {
            let (lines, ended) = session.poll();
            all.extend(lines);
            if let Some(status) = ended {
                return (all, status);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("still running: {all:?}");
    }

    #[test]
    fn closing_the_input_ends_it_and_all_output_is_read() {
        let mut session = run(
            "echo mounted; echo warning >&2; cat >/dev/null; echo unmounted",
            "echo mounted& echo warning 1>&2& more >nul& echo unmounted",
        );
        assert!(!session.stopping());
        assert_eq!(session.poll().1, None);
        session.stop();
        assert!(session.stopping());
        let (mut lines, status) = until_ended(&mut session);
        lines.sort();
        assert_eq!(lines, ["mounted", "unmounted", "warning"]);
        assert!(status.success());
    }

    #[test]
    fn an_early_failure_is_reported_and_a_missing_program_refused() {
        let mut session = run(
            "echo no such store >&2; exit 3",
            "echo no such store 1>&2& exit /b 3",
        );
        let (lines, status) = until_ended(&mut session);
        assert_eq!(lines, ["no such store"]);
        assert_eq!(status.code(), Some(3));
        assert!(!session.finish(Duration::from_secs(1)));
        assert!(Session::start(Path::new("no-such-program"), &[]).is_err());
    }

    #[test]
    fn a_program_left_holding_the_output_does_not_hold_the_window() {
        let mut session = run(
            "echo done; sleep 8 &",
            "echo done& start /b ping -n 9 127.0.0.1",
        );
        let started = Instant::now();
        let (lines, status) = until_ended(&mut session);
        assert!(started.elapsed() < Duration::from_secs(6));
        assert!(lines.iter().any(|line| line == "done"), "{lines:?}");
        assert!(status.success());
    }

    #[test]
    fn a_slow_unmount_is_not_reported_as_done() {
        let mut session = run(
            "cat >/dev/null; sleep 1; echo late",
            "more >nul& ping -n 3 127.0.0.1 >nul& echo late",
        );
        assert!(!session.finish(Duration::from_millis(100)));
        assert!(session.finish(Duration::from_secs(20)));
    }
}
