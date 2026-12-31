//! A running `mount`: its output, and the closing of its input to unmount.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

/// How long a closing window waits for the unmount before leaving it to finish.
const UNMOUNT_WAIT: Duration = Duration::from_secs(10);

pub struct Session {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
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
    /// ended and all of them have been read.
    pub fn poll(&mut self) -> (Vec<String>, Option<ExitStatus>) {
        // Status first: lines written before the exit are then already queued.
        let ended = self.child.try_wait().ok().flatten();
        let lines = match ended {
            Some(_) => self.lines.iter().collect(),
            None => self.lines.try_iter().collect(),
        };
        (lines, ended)
    }
}

impl Drop for Session {
    /// Unmounts and waits, never killing: a writable mount may still be saving.
    fn drop(&mut self) {
        self.stop();
        let until = Instant::now() + UNMOUNT_WAIT;
        while Instant::now() < until && matches!(self.child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The stand-in for `mount` is a shell command.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn until_ended(session: &mut Session) -> (Vec<String>, ExitStatus) {
        let mut all = Vec::new();
        for _ in 0..500 {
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
        let script = "echo mounted; echo warning >&2; cat >/dev/null; echo unmounted";
        let args = ["-c".into(), script.into()];
        let mut session = Session::start(Path::new("sh"), &args).expect("start");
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
    fn a_failure_is_reported_and_a_missing_program_refused() {
        let args = ["-c".into(), "echo no such store >&2; exit 3".into()];
        let mut session = Session::start(Path::new("sh"), &args).expect("start");
        let (lines, status) = until_ended(&mut session);
        assert_eq!(lines, ["no such store"]);
        assert_eq!(status.code(), Some(3));
        assert!(Session::start(Path::new("no-such-program"), &args).is_err());
    }
}
