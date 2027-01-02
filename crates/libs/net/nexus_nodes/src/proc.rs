//! Running a program for its output, for a limited time.

use std::ffi::OsStr;
use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use crate::{Error, printable};

/// The most output read from a program; more is an error.
const MAX_OUTPUT: u64 = 16 << 20;
/// How often a running program is checked.
const POLL: Duration = Duration::from_millis(5);

/// What `program args` prints, if it succeeds within `limit`. It gets no
/// input, so it can't wait for any, and is killed when the time is up. A
/// process it started itself is not: that one may run on, and while it holds
/// the output open, so does the thread reading it. A command that exits soon
/// after can live with that; a program that stays open must not call this over
/// and over without ending those too.
pub fn output(program: &OsStr, args: &[&str], limit: Duration) -> Result<Vec<u8>, Error> {
    let shown = format!("{} {}", program.to_string_lossy(), args.join(" "));
    let fail = |why: String| Error::Tool(format!("{}: {why}", printable(&shown)));
    let deadline = Instant::now() + limit;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => fail("not installed, or not on PATH".to_owned()),
            _ => fail(e.to_string()),
        })?;
    let (stdout, stderr) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(POLL),
            stuck => {
                // Killing can only fail if it has just ended; either way it
                // is reaped.
                let _ = child.kill();
                let _ = child.wait();
                return Err(fail(match stuck {
                    Err(e) => e.to_string(),
                    Ok(_) => format!("no answer after {} s", limit.as_secs_f32()),
                }));
            }
        }
    };
    let collect = |from: Receiver<io::Result<Vec<u8>>>| {
        from.recv_timeout(deadline.saturating_duration_since(Instant::now()).max(POLL))
            .map_err(|_| fail("its output stayed open".to_owned()))?
            .map_err(|e| fail(e.to_string()))
    };
    if !status.success() {
        let said = collect(stderr)?;
        let said = String::from_utf8_lossy(&said);
        let last = said.lines().rev().find(|l| !l.trim().is_empty());
        return Err(fail(
            last.map_or_else(|| status.to_string(), |l| printable(l.trim())),
        ));
    }
    let out = collect(stdout)?;
    if out.len() as u64 > MAX_OUTPUT {
        return Err(fail("too much output".to_owned()));
    }
    Ok(out)
}

/// Reads `pipe` to its end on a thread, so that a full pipe never stalls the
/// program.
fn drain(pipe: Option<impl Read + Send + 'static>) -> Receiver<io::Result<Vec<u8>>> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = match pipe {
            Some(pipe) => pipe.take(MAX_OUTPUT + 1).read_to_end(&mut bytes),
            None => Ok(0),
        };
        // No receiver: the caller gave up on the program.
        let _ = send.send(read.map(|_| bytes));
    });
    receive
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str, limit: Duration) -> Result<Vec<u8>, Error> {
        output(OsStr::new("sh"), &["-c", script], limit)
    }

    #[test]
    fn output_larger_than_a_pipe_is_read_whole() {
        let out = sh("head -c 300000 /dev/zero", Duration::from_secs(20)).expect("ran");
        assert_eq!(out.len(), 300_000);
    }

    #[test]
    fn a_failure_reports_the_programs_last_words_without_escapes() {
        let said = sh(
            "echo first >&2; printf 'bad\\033[2J\\n' >&2; exit 3",
            Duration::from_secs(20),
        )
        .expect_err("failed")
        .to_string();
        assert!(said.ends_with("bad?[2J"), "{said:?}");
    }

    #[test]
    fn a_slow_program_is_given_up_on() {
        let began = Instant::now();
        let said = sh("sleep 30", Duration::from_millis(200))
            .expect_err("late")
            .to_string();
        assert!(said.contains("no answer"), "{said}");
        assert!(began.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_child_left_holding_the_pipe_does_not_hold_the_caller() {
        let began = Instant::now();
        let said = sh("sleep 30 &", Duration::from_millis(500))
            .expect_err("open")
            .to_string();
        assert!(said.contains("stayed open"), "{said}");
        assert!(began.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_missing_program_says_so() {
        let said = output(
            OsStr::new("no-such-program-nxn"),
            &[],
            Duration::from_secs(1),
        );
        assert!(
            said.expect_err("missing")
                .to_string()
                .contains("not installed")
        );
    }
}
