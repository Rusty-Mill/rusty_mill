//! LEL board feed (card #1416, slice 3): runs one controller [`Call`] through
//! the board client, `rusty_mill_board --call OP --board-url URL`.
//!
//! The GUI never holds the board token or an HTTP client (Nano, 2026-11-30):
//! the child inherits `MILL_BOARD_CLIENT_TOKEN` from the GUI's environment and
//! prints the board's reply. [`Board::run`] blocks, so the window calls it on a
//! worker thread and posts the [`Reply`] back to its event loop.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use super::lel_tab::Call;

/// Longer than the client's own 30 s HTTP timeout, so the client normally
/// reports first; past it the child is killed.
const LIMIT: Duration = Duration::from_secs(40);
/// How long the output may stay open after the child is gone: a descendant
/// that inherited a pipe must not hold the reply past the deadline.
const GRACE: Duration = Duration::from_secs(1);
/// How often a running child is checked.
const POLL: Duration = Duration::from_millis(50);
/// The most of a failure's text the tab shows.
const NOTE_MAX: usize = 300;
/// What the client puts before its own failures.
const CLIENT_PREFIX: &str = "rusty_mill_board: ";
/// The most of a reply read; a longer one is refused.
const REPLY_MAX: u64 = 4 << 20;
/// The client run when the config names none.
const DEFAULT_CLIENT: &str = "rusty_mill_board";
/// The tab's note when the config names no board.
pub(crate) const NO_BOARD: &str = "No board set: add board_url under [lel] in the config";

/// Where the board is and which client reaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Board {
    /// The board client program, a path or a name found on `PATH`.
    pub(crate) client: PathBuf,
    /// The board's origin, checked by the client before the token goes out.
    pub(crate) url: String,
}

/// The board's answer to one call: its reply on success, or why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reply {
    pub(crate) ok: bool,
    pub(crate) body: String,
}

impl Reply {
    pub(crate) fn failed(why: impl Into<String>) -> Self {
        Self {
            ok: false,
            body: why.into(),
        }
    }
}

impl Board {
    /// The board the config names, if it names one (`[lel]`).
    pub(crate) fn from_config(cfg: &crate::config::Config) -> Option<Self> {
        Some(Self {
            url: cfg.lel_board_url.clone()?,
            client: cfg
                .lel_board_client
                .clone()
                .unwrap_or_else(|| PathBuf::from(DEFAULT_CLIENT)),
        })
    }

    /// The client's arguments for `call`.
    pub(crate) fn args(&self, call: &Call) -> Vec<String> {
        let mut args = vec!["--call".to_owned()];
        match call {
            Call::Inbox => args.push("inbox_list".to_owned()),
            Call::Act(json) => {
                args.push("inbox_act".to_owned());
                args.push("--call-args".to_owned());
                args.push(json.clone());
            }
        }
        args.push("--board-url".to_owned());
        args.push(self.url.clone());
        args
    }

    /// Runs `call` and waits for the reply, at most [`LIMIT`].
    pub(crate) fn run(&self, call: &Call) -> Reply {
        self.run_within(call, LIMIT)
    }

    fn run_within(&self, call: &Call, limit: Duration) -> Reply {
        let mut cmd = Command::new(&self.client);
        cmd.args(self.args(call))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hide_console(&mut cmd);
        match cmd.spawn() {
            Ok(child) => finish(child, limit),
            Err(e) => Reply::failed(format!(
                "Could not start the board client `{}`: {e}",
                self.client.display()
            )),
        }
    }
}

/// Waits for `child`, reading its output as it comes so a full pipe can't
/// stall it; kills it past `limit`. Output still open at the deadline (a
/// descendant holds the pipe) is a failure, never a wait.
fn finish(mut child: Child, limit: Duration) -> Reply {
    let out = child.stdout.take().map(|r| drain(r, REPLY_MAX + 1));
    let err = child.stderr.take().map(|r| drain(r, REPLY_MAX));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(POLL),
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let deadline = (start + limit).max(Instant::now() + GRACE);
    let (Some(out), Some(err)) = (collect(out, deadline), collect(err, deadline)) else {
        return Reply::failed(match status {
            Some(_) => "The board client left its output open",
            None => "The board did not answer in time",
        });
    };
    match status {
        Some(s) if s.success() && out.len() as u64 > REPLY_MAX => {
            Reply::failed(format!("The board's reply is over {} MiB", REPLY_MAX >> 20))
        }
        Some(s) if s.success() => Reply {
            ok: true,
            body: out.trim().to_owned(),
        },
        Some(s) => Reply::failed(note(&err).unwrap_or_else(|| format!("The board client {s}"))),
        None => Reply::failed(format!(
            "The board did not answer within {} s",
            limit.as_secs()
        )),
    }
}

/// Reads up to `max` bytes, then keeps reading to the end so the child never
/// blocks on a full pipe.
fn drain(r: impl Read + Send + 'static, max: u64) -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut r = r;
        let mut buf = Vec::new();
        let _ = (&mut r).take(max).read_to_end(&mut buf);
        let _ = std::io::copy(&mut r, &mut std::io::sink());
        let _ = tx.send(String::from_utf8_lossy(&buf).into_owned());
    });
    rx
}

/// A drained pipe's text, or `None` if it is still open at `deadline`.
fn collect(rx: Option<Receiver<String>>, deadline: Instant) -> Option<String> {
    let Some(rx) = rx else {
        return Some(String::new());
    };
    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()
}

/// A failure's text for the tab: the client's last stderr line without its
/// program prefix or control characters, capped at [`NOTE_MAX`] characters;
/// `None` if it said nothing.
fn note(stderr: &str) -> Option<String> {
    let line = stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())?;
    let line: String = line
        .strip_prefix(CLIENT_PREFIX)
        .unwrap_or(line)
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    Some(match line.char_indices().nth(NOTE_MAX) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line,
    })
}

/// No console window flashes up for the child of a GUI program on Windows.
#[cfg(windows)]
fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(client: &str) -> Board {
        Board {
            client: PathBuf::from(client),
            url: "https://board.example".to_owned(),
        }
    }

    #[test]
    fn builds_the_client_arguments() {
        let b = board("rusty_mill_board");
        assert_eq!(
            b.args(&Call::Inbox),
            [
                "--call",
                "inbox_list",
                "--board-url",
                "https://board.example"
            ]
        );
        assert_eq!(
            b.args(&Call::Act(r#"{"id":"T1"}"#.to_owned())),
            [
                "--call",
                "inbox_act",
                "--call-args",
                r#"{"id":"T1"}"#,
                "--board-url",
                "https://board.example"
            ]
        );
    }

    #[test]
    fn a_failure_note_is_the_last_line_without_the_prefix() {
        let err = "warn: something\nrusty_mill_board: inbox_list: HTTP 401: no\n\n";
        assert_eq!(note(err).as_deref(), Some("inbox_list: HTTP 401: no"));
        assert_eq!(note("  \n"), None);
        assert_eq!(note("a\u{1b}[31mb\u{7}").as_deref(), Some("a[31mb"));
        let long = "é".repeat(NOTE_MAX + 5);
        let cut = note(&long).expect("note");
        assert_eq!(cut.chars().count(), NOTE_MAX + 1);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn the_config_names_the_board() {
        let mut cfg = crate::config::Config::default();
        assert_eq!(Board::from_config(&cfg), None);
        cfg.lel_board_url = Some("https://b".to_owned());
        assert_eq!(
            Board::from_config(&cfg),
            Some(Board {
                client: PathBuf::from("rusty_mill_board"),
                url: "https://b".to_owned(),
            })
        );
        cfg.lel_board_client = Some(PathBuf::from("/opt/mb"));
        assert_eq!(
            Board::from_config(&cfg).map(|b| b.client),
            Some(PathBuf::from("/opt/mb"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_oversized_reply_is_refused() {
        let _scripts = scripts();
        let big = script("big", "head -c 4194400 /dev/zero | tr '\\0' a");
        let r = board(big.to_str().expect("utf-8")).run(&Call::Inbox);
        assert_eq!(r, Reply::failed("The board's reply is over 4 MiB"));
    }

    #[test]
    fn a_missing_client_says_so() {
        let r = board("rusty-term-no-such-board-client").run(&Call::Inbox);
        assert!(!r.ok);
        assert!(
            r.body.starts_with("Could not start the board client"),
            "{}",
            r.body
        );
    }

    /// Serializes the script tests: a script written while another test
    /// forks can be held open for writing in that child, and then fails to
    /// run with `ETXTBSY`.
    #[cfg(unix)]
    static SCRIPTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[cfg(unix)]
    fn scripts() -> std::sync::MutexGuard<'static, ()> {
        SCRIPTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A stand-in client: a shell script that answers like `rusty_mill_board`.
    #[cfg(unix)]
    fn script(name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("rusty-term-lel-feed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("script");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        path
    }

    #[cfg(unix)]
    #[test]
    fn a_reply_is_the_client_stdout_and_a_failure_its_stderr() {
        let _scripts = scripts();
        let ok = script("ok", r#"echo "[] $2 $4""#);
        let b = Board {
            client: ok,
            url: "http://127.0.0.1:1".to_owned(),
        };
        assert_eq!(
            b.run(&Call::Inbox),
            Reply {
                ok: true,
                body: "[] inbox_list http://127.0.0.1:1".to_owned()
            }
        );
        let bad = script(
            "bad",
            "echo 'rusty_mill_board: inbox_list: HTTP 401: denied' >&2; exit 1",
        );
        assert_eq!(
            board(bad.to_str().expect("utf-8")).run(&Call::Inbox),
            Reply::failed("inbox_list: HTTP 401: denied")
        );
        let mute = script("mute", "exit 3");
        let r = board(mute.to_str().expect("utf-8")).run(&Call::Inbox);
        assert!(
            !r.ok && r.body.starts_with("The board client"),
            "{}",
            r.body
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_client_past_the_limit_is_killed() {
        let _scripts = scripts();
        let slow = script("slow", "exec sleep 30");
        let start = Instant::now();
        let r = board(slow.to_str().expect("utf-8"))
            .run_within(&Call::Inbox, Duration::from_millis(200));
        assert!(start.elapsed() < Duration::from_secs(10));
        assert_eq!(r, Reply::failed("The board did not answer within 0 s"));
    }

    #[cfg(unix)]
    #[test]
    fn a_descendant_holding_the_pipe_cannot_stall_the_reply() {
        let _scripts = scripts();
        // The child exits at once, but a grandchild keeps stdout open.
        let fork = script("fork", "sleep 30 &\necho '[]'");
        let start = Instant::now();
        let r = board(fork.to_str().expect("utf-8"))
            .run_within(&Call::Inbox, Duration::from_millis(200));
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
        assert_eq!(r, Reply::failed("The board client left its output open"));
        // Killed past the limit, but a grandchild still holds the pipe.
        let hang = script("hang", "sleep 30\necho never");
        let start = Instant::now();
        let r = board(hang.to_str().expect("utf-8"))
            .run_within(&Call::Inbox, Duration::from_millis(200));
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
        assert_eq!(r, Reply::failed("The board did not answer in time"));
    }
}
