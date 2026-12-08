//! A network trace for every client (C68): with `RUSTY_MUX_TRACE=FILE` set,
//! each frame a connection sends or receives adds one line to `FILE`:
//! microseconds since the first frame, `>` (sent) or `<` (received), the
//! message's kind and the frame's size in bytes. Never a payload: the line
//! is built from the kind's name and a length, so terminal text, keystrokes
//! and file contents cannot reach it.
//!
//! The file is created owner-only and appended to, so a trace can span
//! several runs. A file that cannot be opened turns the trace off with one
//! line on stderr.

use std::fmt::{self, Debug, Write as _};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// Which way a frame went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Sent,
    Received,
}

struct Trace {
    since: Instant,
    file: Mutex<File>,
}

static TRACE: OnceLock<Option<Trace>> = OnceLock::new();

/// The variable that names the trace file.
pub const VAR: &str = "RUSTY_MUX_TRACE";

fn open(path: &str) -> Option<Trace> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(path) {
        Ok(file) => Some(Trace {
            since: Instant::now(),
            file: Mutex::new(file),
        }),
        Err(e) => {
            eprintln!("rusty-mux: {VAR} {path}: {e}; no trace");
            None
        }
    }
}

fn active() -> Option<&'static Trace> {
    TRACE
        .get_or_init(|| {
            std::env::var(VAR)
                .ok()
                .filter(|p| !p.is_empty())
                .and_then(|p| open(&p))
        })
        .as_ref()
}

/// Notes one frame of `bytes` bytes carrying `message`, if tracing is on.
/// Only the message's kind (its variant's name) is read from it.
pub fn note(way: Way, message: &impl Debug, bytes: usize) {
    let Some(trace) = active() else {
        return;
    };
    let line = line(
        trace.since.elapsed().as_micros(),
        way,
        &kind_of(message),
        bytes,
    );
    if let Ok(mut file) = trace.file.lock()
        && let Err(e) = file.write_all(line.as_bytes())
    {
        eprintln!("rusty-mux: {VAR}: {e}");
    }
}

fn line(micros: u128, way: Way, kind: &str, bytes: usize) -> String {
    let arrow = match way {
        Way::Sent => '>',
        Way::Received => '<',
    };
    format!("{micros} {arrow} {kind} {bytes}\n")
}

/// The variant name of a message's `Debug` form, without formatting its
/// fields: the sink refuses the first character past the name.
fn kind_of(message: &impl Debug) -> String {
    struct Name(String);
    impl fmt::Write for Name {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            for c in s.chars() {
                if !c.is_ascii_alphanumeric() {
                    return Err(fmt::Error);
                }
                self.0.push(c);
            }
            Ok(())
        }
    }
    let mut name = Name(String::new());
    let _ = write!(name, "{message:?}");
    name.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    enum Sample {
        Output { _data: Vec<u8> },
        Sync,
    }

    #[test]
    fn a_line_is_time_direction_kind_and_size() {
        assert_eq!(line(12, Way::Sent, "Sync", 9), "12 > Sync 9\n");
        assert_eq!(line(3, Way::Received, "Output", 70), "3 < Output 70\n");
    }

    #[test]
    fn the_kind_never_holds_a_payload() {
        let secret = Sample::Output {
            _data: b"hunter2".to_vec(),
        };
        assert_eq!(kind_of(&secret), "Output");
        assert_eq!(kind_of(&Sample::Sync), "Sync");
        assert!(!line(0, Way::Sent, &kind_of(&secret), 7).contains("hunter2"));
    }
}
