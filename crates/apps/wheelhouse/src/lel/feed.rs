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

use rusty_board_ui::NOT_STARTED;
pub(crate) use rusty_board_ui::Reply;

use super::tab::Call;

/// Longer than the client's own 30 s HTTP timeout, so the client normally
/// reports first; past it the child is killed.
const LIMIT: Duration = Duration::from_secs(40);
/// How long the output may stay open after the child is gone: a descendant
/// that inherited a pipe must not hold the reply past the deadline.
const GRACE: Duration = Duration::from_secs(1);
/// How often a pipe reader looks again while its pipe has nothing to read.
#[cfg(windows)]
const PIPE_POLL: Duration = Duration::from_millis(20);
/// How much a pipe reader takes per read.
const CHUNK: usize = 8192;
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
/// Cards per tag the "waiting on you" tab reads at once.
const WAITING_PAGE: u32 = 200;

pub(crate) const NO_BOARD: &str = "No board set: add url under [board] in the config";

/// Where the board is and which client reaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    /// The board client program, a path or a name found on `PATH`.
    pub(crate) client: PathBuf,
    /// The board's origin, checked by the client before the token goes out.
    pub(crate) url: String,
}

impl Board {
    /// The board the config names, if it names one: `[board] url`/`client`
    /// first, else `[lel] board_url`/`board_client` (D1055).
    pub fn from_config(cfg: &rusty_term::config::Config) -> Option<Self> {
        Self::from_settings(cfg.hosted("board", "url"), cfg.hosted("board", "client")).or_else(
            || {
                Self::from_settings(
                    cfg.hosted("lel", "board_url"),
                    cfg.hosted("lel", "board_client"),
                )
            },
        )
    }

    /// The board at `url` (none: no board), run by `client` (default
    /// `rusty_mill_board`, found on `PATH`).
    fn from_settings(url: Option<&str>, client: Option<&str>) -> Option<Self> {
        Some(Self {
            url: url?.to_owned(),
            client: PathBuf::from(client.unwrap_or(DEFAULT_CLIENT)),
        })
    }

    /// The client's arguments for `call`.
    pub(crate) fn args(&self, call: &Call) -> Vec<String> {
        match call {
            Call::Inbox => self.argv("inbox_list", None),
            Call::Act(args) => {
                self.write_argv(&crate::board::Write::InboxAct { args: args.clone() })
            }
        }
    }

    /// The client's arguments for operation `op` with optional JSON `args`.
    fn argv(&self, op: &str, args: Option<&str>) -> Vec<String> {
        let mut argv = vec!["--call".to_owned(), op.to_owned()];
        if let Some(json) = args {
            argv.push("--call-args".to_owned());
            argv.push(json.to_owned());
        }
        argv.push("--board-url".to_owned());
        argv.push(self.url.clone());
        argv
    }

    /// Runs `call` and waits for the reply, at most [`LIMIT`].
    pub(crate) fn run(&self, call: &Call) -> Reply {
        self.exec(self.args(call), LIMIT)
    }

    /// Runs one read of the "waiting on you" tab, at most [`LIMIT`]: the inbox,
    /// or the cards carrying a tag (every project, one page of [`WAITING_PAGE`]; a
    /// longer list comes back with a cursor, which the tab refuses to show).
    pub(crate) fn run_waiting(&self, read: super::waiting_tab::Read) -> Reply {
        self.exec(self.waiting_args(read), LIMIT)
    }

    /// The client's arguments for one read of the "waiting on you" tab.
    fn waiting_args(&self, read: super::waiting_tab::Read) -> Vec<String> {
        match read.tag() {
            None => self.argv("inbox_list", None),
            Some(tag) => {
                // Every project status: a paused or archived project's open card still waits.
                let args = format!(
                    r#"{{"tag":"{tag}","limit":{WAITING_PAGE},"project_status":["active","paused","experiment","archived"]}}"#
                );
                self.argv("board_list", Some(&args))
            }
        }
    }

    /// Runs a Mill Board tab read, at most [`LIMIT`]. Same client, limits and
    /// token handling as [`Board::run`]; the closed [`Read`] enum is what
    /// keeps this to reads.
    pub(crate) fn run_read(&self, read: &crate::board::Read) -> Reply {
        self.exec(self.argv(read.op(), read.args().as_deref()), LIMIT)
    }

    /// Runs a Mill Board tab write, at most [`LIMIT`]: one call, never
    /// repeated here. The closed [`Write`](crate::board::Write) enum is what
    /// keeps this to the tab's writes.
    #[allow(dead_code)] // called by the tab in W2 (#1810)
    pub(crate) fn run_write(&self, write: &crate::board::Write) -> Reply {
        self.exec(self.write_argv(write), LIMIT)
    }

    /// The client's arguments for `write`: its op and JSON, nothing else.
    pub(crate) fn write_argv(&self, write: &crate::board::Write) -> Vec<String> {
        self.argv(write.op(), Some(&write.args()))
    }

    #[cfg(test)]
    fn run_within(&self, call: &Call, limit: Duration) -> Reply {
        self.exec(self.args(call), limit)
    }

    fn exec(&self, argv: Vec<String>, limit: Duration) -> Reply {
        let mut cmd = Command::new(&self.client);
        cmd.args(argv)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hide_console(&mut cmd);
        match cmd.spawn() {
            Ok(child) => finish(child, limit),
            Err(e) => Reply::failed(format!("{NOT_STARTED} `{}`: {e}", self.client.display())),
        }
    }
}

/// Waits for `child`, reading its output as it comes so a full pipe can't
/// stall it; kills it past `limit`. Output still open at the deadline (a
/// descendant holds the pipe) is a failure, never a wait.
fn finish(mut child: Child, limit: Duration) -> Reply {
    let start = Instant::now();
    // The readers stop by this deadline even if a descendant keeps a pipe
    // open, so no call leaves a thread or pipe behind for longer.
    let last = start + limit + GRACE;
    let out = child.stdout.take().map(|r| drain(r, REPLY_MAX + 1, last));
    let err = child.stderr.take().map(|r| drain(r, REPLY_MAX, last));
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

/// Readers still running, for the tests that check they all stop.
static READERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Keeps up to `max` bytes of a pipe and reads past them to the end, so the
/// child never blocks on a full pipe. Stops at `last` even if the pipe is
/// still open (a descendant holds it), so the thread never outlives the call.
fn drain<P: Pipe>(mut r: P, max: u64, last: Instant) -> Receiver<Option<String>> {
    use std::sync::atomic::Ordering;
    let (tx, rx) = mpsc::channel();
    READERS.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; CHUNK];
        let mut closed = false;
        while readable(&r, last) {
            match r.read(&mut chunk) {
                Ok(0) => {
                    closed = true;
                    break;
                }
                Ok(n) => {
                    let room = usize::try_from(max)
                        .unwrap_or(usize::MAX)
                        .saturating_sub(buf.len());
                    buf.extend_from_slice(&chunk[..n.min(room)]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => {
                    closed = true;
                    break;
                }
            }
        }
        drop(r);
        // Output cut off by the deadline is no reply.
        let _ = tx.send(closed.then(|| String::from_utf8_lossy(&buf).into_owned()));
        READERS.fetch_sub(1, Ordering::SeqCst);
    });
    rx
}

/// A child's output pipe that can be checked for data without blocking.
#[cfg(unix)]
trait Pipe: Read + std::os::fd::AsRawFd + Send + 'static {}
#[cfg(unix)]
impl<T: Read + std::os::fd::AsRawFd + Send + 'static> Pipe for T {}
#[cfg(windows)]
trait Pipe: Read + std::os::windows::io::AsRawHandle + Send + 'static {}
#[cfg(windows)]
impl<T: Read + std::os::windows::io::AsRawHandle + Send + 'static> Pipe for T {}

/// Waits until `pipe` has data or is closed (a read then returns at once);
/// `false` once `last` passes first.
#[cfg(unix)]
fn readable(pipe: &impl Pipe, last: Instant) -> bool {
    loop {
        let left = last.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let mut fd = libc::pollfd {
            fd: pipe.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = libc::c_int::try_from(left.as_millis().max(1)).unwrap_or(libc::c_int::MAX);
        // SAFETY: one valid pollfd on a descriptor `pipe` owns for this call.
        let n = unsafe { libc::poll(&mut fd, 1, ms) };
        // Data, hang-up or an error: the read that follows answers which.
        if n > 0
            || (n < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted)
        {
            return true;
        }
    }
}

/// Waits until `pipe` has data or is closed (a read then returns at once);
/// `false` once `last` passes first. Anonymous pipes can't be waited on, so
/// this asks `PeekNamedPipe` every [`PIPE_POLL`].
#[cfg(windows)]
fn readable(pipe: &impl Pipe, last: Instant) -> bool {
    loop {
        // The deadline first, so a pipe that never runs dry still stops.
        if Instant::now() >= last {
            return false;
        }
        // SAFETY: the handle is the open read end of the child's pipe, owned
        // by `pipe` for the whole call.
        match unsafe { rusty_win32::handle::pipe_bytes_available(pipe.as_raw_handle()) } {
            // Data, or a broken pipe (the writers are gone): read it.
            Ok(n) if n > 0 => return true,
            Err(_) => return true,
            Ok(_) => {}
        }
        std::thread::sleep(PIPE_POLL);
    }
}

/// A drained pipe's text, or `None` if it is still open at `deadline`.
fn collect(rx: Option<Receiver<Option<String>>>, deadline: Instant) -> Option<String> {
    let Some(rx) = rx else {
        return Some(String::new());
    };
    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()
        .flatten()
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
    fn the_waiting_tab_reads_the_inbox_and_cards_by_tag_only() {
        use super::super::waiting::Group;
        use super::super::waiting_tab::Read;
        let b = Board::from_settings(Some("http://b"), Some("c")).unwrap();
        assert_eq!(b.waiting_args(Read::Inbox)[..2], ["--call", "inbox_list"]);
        let cards = b.waiting_args(Read::Cards(Group::Choose));
        assert_eq!(cards[..2], ["--call", "board_list"]);
        let args: rusty_json::Value = rusty_json::Value::parse(&cards[3]).unwrap();
        assert_eq!(args.get("tag").and_then(|v| v.as_str()), Some("needs-nano"));
        let statuses = args
            .get("project_status")
            .and_then(|v| v.as_array())
            .unwrap();
        assert_eq!(statuses.len(), 4, "every project status, not only active");
        let todo = b.waiting_args(Read::Cards(Group::Do));
        assert!(todo[3].contains("needs-hands-on"));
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
    fn the_settings_name_the_board() {
        assert_eq!(Board::from_settings(None, Some("/opt/mb")), None);
        assert_eq!(
            Board::from_settings(Some("https://b"), None),
            Some(Board {
                client: PathBuf::from("rusty_mill_board"),
                url: "https://b".to_owned(),
            })
        );
        assert_eq!(
            Board::from_settings(Some("https://b"), Some("/opt/mb")).map(|b| b.client),
            Some(PathBuf::from("/opt/mb"))
        );
    }

    #[test]
    fn a_saved_lel_section_names_the_board() {
        let dir = std::env::temp_dir().join(format!("wheelhouse-lel-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("config.toml");
        std::fs::write(
            &file,
            "[window]\nfont_size = 14\n\n[lel]\nboard_url = \"https://b\"\nboard_client = \"/opt/mb\"\n",
        )
        .expect("write");
        let args = ["--config".to_owned(), file.display().to_string()];
        let (cfg, warnings) = rusty_term::config::Config::load(&args);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            Board::from_config(&cfg),
            Some(Board {
                client: PathBuf::from("/opt/mb"),
                url: "https://b".to_owned(),
            })
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn board_from(toml: &str, tag: &str) -> Option<Board> {
        let dir = std::env::temp_dir().join(format!("wheelhouse-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("config.toml");
        std::fs::write(&file, toml).expect("write");
        let args = ["--config".to_owned(), file.display().to_string()];
        let (cfg, warnings) = rusty_term::config::Config::load(&args);
        assert!(warnings.is_empty(), "{warnings:?}");
        let _ = std::fs::remove_dir_all(&dir);
        Board::from_config(&cfg)
    }

    #[test]
    fn a_board_section_names_the_board_and_beats_lel() {
        let got = board_from(
            "[board]\nurl = \"https://new\"\nclient = \"/opt/new\"\n\n[lel]\nboard_url = \"https://old\"\n",
            "board-cfg",
        );
        assert_eq!(
            got,
            Some(Board {
                client: PathBuf::from("/opt/new"),
                url: "https://new".to_owned(),
            })
        );
    }

    #[test]
    fn no_board_or_lel_section_means_no_board() {
        assert_eq!(
            board_from("[window]\nfont_size = 14\n", "no-board-cfg"),
            None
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
    #[cfg(any(unix, windows))]
    static SCRIPTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[cfg(any(unix, windows))]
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

    #[test]
    fn a_tab_read_names_its_operation_and_arguments() {
        use crate::board::Read;
        let b = board("rusty_mill_board");
        assert_eq!(
            b.argv(Read::Columns.op(), Read::Columns.args().as_deref()),
            [
                "--call",
                "board_columns",
                "--board-url",
                "https://board.example"
            ]
        );
        let m = Read::Milestones {
            project: "w".into(),
        };
        assert_eq!(
            b.argv(m.op(), m.args().as_deref()),
            [
                "--call",
                "board_milestones",
                "--call-args",
                r#"{"project":"w"}"#,
                "--board-url",
                "https://board.example"
            ]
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
        // A grandchild that never stops writing: the pipe never runs dry.
        let chatty = script("chatty", "yes &\nsleep 30");
        let r = board(chatty.to_str().expect("utf-8"))
            .run_within(&Call::Inbox, Duration::from_millis(200));
        assert_eq!(r, Reply::failed("The board did not answer in time"));
        // The readers stop by their own deadline (limit + 1 s), well before
        // the 30 s grandchildren exit.
        let start = Instant::now();
        while READERS.load(std::sync::atomic::Ordering::SeqCst) > 0 {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "pipe readers still running"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A stand-in client on Windows: a batch file (`std` runs it through
    /// `cmd.exe`).
    #[cfg(windows)]
    fn batch(name: &str, body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rusty-term-lel-feed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(format!("{name}.cmd"));
        std::fs::write(&path, format!("@echo off\r\n{body}\r\n")).expect("batch file");
        path
    }

    /// Waits for the marker a stand-in's grandchild writes once it is
    /// running (its PID), proving the descendant really started, then kills
    /// it so no fixture outlives the test.
    #[cfg(windows)]
    fn reap_marked(marker: &std::path::Path) {
        let start = Instant::now();
        let pid = loop {
            let text = std::fs::read_to_string(marker).unwrap_or_default();
            if let Ok(pid) = text.trim().parse::<u32>() {
                break pid;
            }
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "the stand-in's grandchild never started: {}",
                marker.display()
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        let _ = Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = std::fs::remove_file(marker);
    }

    /// The Windows `PeekNamedPipe` loop, with each case pinned to its exact
    /// outcome so a stand-in that never launches (a spawn error fails at
    /// once, with no readers) cannot pass:
    /// - hold: the client exits at once while a silent grandchild keeps
    ///   stdout open, so the reply is "left its output open";
    /// - flood: the client is killed at the limit while a grandchild writes
    ///   without pause, so the reply is "did not answer in time".
    ///
    /// Each grandchild writes its PID to a marker once running; the test
    /// waits for it (proof the descendant reached that state) and kills it.
    #[cfg(windows)]
    #[test]
    fn windows_readers_stop_when_a_descendant_holds_or_floods_the_pipe() {
        let _scripts = scripts();
        let wait_readers = || {
            let start = Instant::now();
            while READERS.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "pipe readers still running"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        // A grandchild running `script`; its `{mark}` writes the PID marker.
        let grandchild = |name: &str, script: &str| {
            let mark = format!("Set-Content -LiteralPath '%~dp0{name}.pid' -Value $PID");
            format!(
                "powershell -NoProfile -Command \"{}\"",
                script.replace("{mark}", &mark)
            )
        };
        // The marker path next to a fixture, cleared of any earlier run.
        let fresh_marker = |client: &std::path::Path, name: &str| {
            let m = client.with_file_name(format!("{name}.pid"));
            let _ = std::fs::remove_file(&m);
            m
        };
        let hold = batch(
            "hold",
            &format!(
                "start \"\" /b {}\r\necho []",
                grandchild("hold", "{mark}; Start-Sleep 30")
            ),
        );
        let hold_pid = fresh_marker(&hold, "hold");
        let start = Instant::now();
        let r = Board {
            client: hold,
            url: "https://board.example".to_owned(),
        }
        .run_within(&Call::Inbox, Duration::from_millis(200));
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
        assert_eq!(r, Reply::failed("The board client left its output open"));
        wait_readers();
        reap_marked(&hold_pid);

        // A writer that never pauses, so the pipe is never empty and the
        // reader's deadline check must come before its data check. It marks
        // only after its first write is flushed; the limit leaves it time to
        // start before the kill.
        let flood = batch(
            "flood",
            &grandchild(
                "flood",
                "$b = 'x' * 65536; [Console]::Out.Write($b); [Console]::Out.Flush(); {mark}; \
                 while ($true) { [Console]::Out.Write($b) }",
            ),
        );
        let flood_pid = fresh_marker(&flood, "flood");
        let start = Instant::now();
        let r = Board {
            client: flood,
            url: "https://board.example".to_owned(),
        }
        .run_within(&Call::Inbox, Duration::from_secs(5));
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "{:?}",
            start.elapsed()
        );
        assert_eq!(r, Reply::failed("The board did not answer in time"));
        // Marked by the time the reply came, so output was flowing before the
        // readers' deadline.
        assert!(
            flood_pid.exists(),
            "the writer never produced output before the deadline"
        );
        wait_readers();
        reap_marked(&flood_pid);
    }

    #[test]
    fn the_client_argv_is_the_op_and_its_json_only() {
        use rusty_board_ui::write::CommentKind;
        let board = Board {
            client: "rusty_mill_board".into(),
            url: "https://b.example".to_owned(),
        };
        for w in [
            crate::board::Write::Comment {
                id: "#1809".into(),
                text: "a \"quoted\" note".into(),
                kind: CommentKind::Note,
                resolves: None,
            },
            crate::board::Write::Move {
                id: "#1809".into(),
                to: "blocked".into(),
                state: Some("waits".into()),
                if_rev: 4,
            },
            crate::board::Write::InboxAct {
                args: r#"{"id":"T1/msg:12/3","rev":41,"dry_run":true,"action":"approve"}"#.into(),
            },
        ] {
            assert_eq!(
                board.write_argv(&w),
                [
                    "--call",
                    w.op(),
                    "--call-args",
                    &w.args(),
                    "--board-url",
                    "https://b.example"
                ]
            );
        }
    }
}
