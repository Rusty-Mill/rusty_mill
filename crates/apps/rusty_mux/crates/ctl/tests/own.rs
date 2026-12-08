//! `rusty-mux-ctl own` against a real server (C46): it owns what it
//! launches, nobody else may change that, and a dropped connection is taken
//! over again inside the server's grace.

#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener as StdListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusty_json::Value;
use rusty_mux_core::BlockId;
use rusty_mux_proto::{Features, Message, decode, encode};
use rusty_mux_server::{Config, ConsoleHost, serve};
use rusty_tokio::io::UnixListener;
use rusty_tokio::{Builder, LocalOptions};

const PATIENCE: Duration = Duration::from_secs(20);

fn socket_path(tag: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "rusty-mux-own-{tag}-{}-{n}.sock",
        std::process::id()
    ))
}

fn start_server() -> PathBuf {
    let path = socket_path("srv");
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let bind_path = path.clone();
    let config = Config {
        program: "/bin/sh".into(),
        args: Vec::new(),
        cwd: "/".into(),
        console_host: ConsoleHost::default(),
        state_dir: None,
        protected: Default::default(),
        git_bases: Default::default(),
        park_after: None,
        controls: Default::default(),
        plugins: Default::default(),
        grapheme_clustering: false,
        config_file: None,
    };
    std::thread::spawn(move || {
        let runtime = Builder::new_current_thread()
            .build_local(&LocalOptions::default())
            .expect("runtime");
        runtime.block_on(async move {
            let listener = UnixListener::bind(&bind_path).expect("bind");
            ready_tx.send(()).expect("signal ready");
            serve(listener, config).await.expect("serve");
        });
    });
    ready_rx.recv_timeout(PATIENCE).expect("server bound");
    path
}

/// A socket that forwards each connection to `server`, and can cut every
/// connection it carries, as a network drop would.
struct Proxy {
    path: PathBuf,
    open: Arc<Mutex<Vec<UnixStream>>>,
}

impl Proxy {
    fn to(server: &Path) -> Self {
        let path = socket_path("proxy");
        let listener = StdListener::bind(&path).expect("bind the proxy");
        let open = Arc::new(Mutex::new(Vec::new()));
        let (server, carried) = (server.to_owned(), open.clone());
        std::thread::spawn(move || {
            for client in listener.incoming() {
                let Ok(client) = client else { return };
                let Ok(upstream) = UnixStream::connect(&server) else {
                    return;
                };
                let mut carried = carried.lock().expect("lock");
                carried.push(client.try_clone().expect("clone"));
                carried.push(upstream.try_clone().expect("clone"));
                pump(
                    client.try_clone().expect("clone"),
                    upstream.try_clone().expect("clone"),
                );
                pump(upstream, client);
            }
        });
        Self { path, open }
    }

    fn cut(&self) {
        for stream in self.open.lock().expect("lock").drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn pump(mut from: UnixStream, mut to: UnixStream) {
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut from, &mut to);
        let _ = to.shutdown(Shutdown::Write);
    });
}

fn ctl(socket: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rusty-mux-ctl"))
        .env_remove("RUSTY_MUX_SOCKET")
        .env_remove("RUSTY_MUX_SESSION")
        .env_remove("RUSTY_MUX_WINDOW")
        .env_remove("RUSTY_MUX_BLOCK")
        .env_remove("RUSTY_MUX_CONFIG")
        .arg("--socket")
        .arg(socket)
        .args(args)
        .output()
        .expect("run rusty-mux-ctl")
}

fn ok(socket: &Path, args: &[&str]) -> String {
    let output = ctl(socket, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .trim()
        .to_owned()
}

fn window(socket: &Path) -> String {
    let session = ok(socket, &["create-session", "--name", "s"]);
    ok(
        socket,
        &["create-window", "--session", &session, "--name", "w"],
    )
}

/// A running `own`, its stdin and its stdout by line.
struct Own {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl Own {
    fn start(socket: &Path) -> Self {
        Self::inheriting(socket, Vec::new())
    }

    /// `own`, with `fds` at its descriptors 3, 4, and on.
    fn inheriting(socket: &Path, fds: Vec<OwnedFd>) -> Self {
        use std::os::unix::process::CommandExt;
        let mut command = Command::new(env!("CARGO_BIN_EXE_rusty-mux-ctl"));
        command
            .env_remove("RUSTY_MUX_SOCKET")
            .arg("--socket")
            .arg(socket)
            .arg("own")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        // Lifted clear of 3 and up first, so no move overwrites a source.
        let lifted: Vec<OwnedFd> = fds.iter().map(lift).collect();
        let raw: Vec<i32> = lifted.iter().map(AsRawFd::as_raw_fd).collect();
        // SAFETY: dup2 is a raw syscall, async-signal-safe, and the closure
        // allocates nothing; dup2 clears close-on-exec on its target.
        unsafe {
            command.pre_exec(move || {
                for (i, fd) in raw.iter().enumerate() {
                    let to = 3 + i32::try_from(i).unwrap_or(i32::MAX);
                    rusty_libc::fd::dup2(*fd, to)
                        .map_err(|e| std::io::Error::from_raw_os_error(e.0))?;
                }
                Ok(())
            });
        }
        let mut child = command.spawn().expect("start own");
        drop((fds, lifted));
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }

    fn send(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin open");
        writeln!(stdin, "{line}").expect("write a request");
    }

    fn line(&mut self) -> Value {
        let mut line = String::new();
        self.stdout.read_line(&mut line).expect("read a line");
        assert!(!line.is_empty(), "own ended early");
        Value::from_json_str(&line).expect("a JSON line")
    }

    /// Lines until one has `key` equal to `want`.
    fn until(&mut self, key: &str, want: &str) -> Value {
        loop {
            let line = self.line();
            if line.get(key).and_then(Value::as_str) == Some(want) {
                return line;
            }
        }
    }

    fn answer(&mut self, id: u64) -> Value {
        loop {
            let line = self.line();
            if line.get("id").and_then(Value::as_u64) == Some(id) {
                return line;
            }
        }
    }

    fn launch(&mut self, id: u64, window: &str) -> String {
        self.send(&format!(
            r#"{{"id":{id},"op":"launch","window":"{window}"}}"#
        ));
        let answer = self.answer(id);
        assert_eq!(answer.get("ok"), Some(&Value::Bool(true)), "{answer:?}");
        answer["block"].as_str().expect("a block id").to_owned()
    }
}

/// A close-on-exec copy of `fd` at 100 or above.
fn lift(fd: &OwnedFd) -> OwnedFd {
    let copy = rusty_libc::fd::fcntl(fd.as_raw_fd(), rusty_libc::fd::F_DUPFD_CLOEXEC, 100)
        .expect("F_DUPFD_CLOEXEC");
    // SAFETY: `copy` was just returned and nothing else owns it.
    unsafe { OwnedFd::from_raw_fd(copy) }
}

impl Drop for Own {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The block's `owner` in a JSON listing.
fn owner(socket: &Path, block: &str) -> Value {
    ok(socket, &["--json", "list"])
        .lines()
        .map(|l| Value::from_json_str(l).expect("JSON"))
        .find(|e| e.get("block").and_then(Value::as_str) == Some(block))
        .expect("the block is listed")["owner"]
        .clone()
}

#[test]
fn own_owns_what_it_launches_and_hears_of_it() {
    let socket = start_server();
    let window = window(&socket);
    let mut own = Own::start(&socket);
    let block = own.launch(1, &window);
    assert!(
        owner(&socket, &block).as_str().is_some(),
        "owned by own's client"
    );

    let other = ctl(&socket, &["close-block", "--block", &block]);
    assert_eq!(other.status.code(), Some(1), "{other:?}");
    assert!(
        String::from_utf8_lossy(&other.stderr).contains("owned"),
        "{other:?}"
    );

    own.send(r#"{"id":"bad","op":"fly"}"#);
    let refused = own.until("id", "bad");
    assert_eq!(refused.get("ok"), Some(&Value::Bool(false)));

    own.send(&format!(r#"{{"id":2,"op":"close","block":"{block}"}}"#));
    assert_eq!(own.answer(2).get("ok"), Some(&Value::Bool(true)));
    let closed = own.until("event", "block-closed");
    assert_eq!(closed["block"].as_str(), Some(block.as_str()));
}

#[test]
fn own_takes_its_client_over_after_a_drop() {
    let socket = start_server();
    let proxy = Proxy::to(&socket);
    let window = window(&socket);
    let mut own = Own::start(&proxy.path);
    let block = own.launch(1, &window);
    let before = owner(&socket, &block);

    proxy.cut();
    let reconnected = own.until("event", "reconnected");
    assert_eq!(reconnected.get("resumed"), Some(&Value::Bool(true)));
    assert_eq!(
        owner(&socket, &block),
        before,
        "the same client still owns it"
    );

    own.send(&format!(r#"{{"id":2,"op":"close","block":"{block}"}}"#));
    assert_eq!(own.answer(2).get("ok"), Some(&Value::Bool(true)));
}

#[test]
fn the_end_of_stdin_leaves_the_block_to_orphan() {
    let socket = start_server();
    let window = window(&socket);
    let mut own = Own::start(&socket);
    let block = own.launch(1, &window);
    own.stdin = None;
    let status = own.child.wait().expect("own exits");
    assert!(status.success(), "{status:?}");
    // Kept for the server's grace: still owned, so still refused.
    let other = ctl(&socket, &["close-block", "--block", &block]);
    assert_eq!(other.status.code(), Some(1), "{other:?}");
}

/// The next message on `stream`, kept whole across reads in `buf`.
fn next(stream: &mut UnixStream, buf: &mut Vec<u8>) -> Message {
    loop {
        if let Some((message, used)) = decode(buf).expect("decode") {
            buf.drain(..used);
            return message;
        }
        let mut chunk = [0u8; 4096];
        let n = std::io::Read::read(stream, &mut chunk).expect("read");
        assert!(n > 0, "server closed the connection");
        buf.extend_from_slice(&chunk[..n]);
    }
}

fn send(stream: &mut UnixStream, message: &Message) {
    stream
        .write_all(&encode(message).expect("encode"))
        .expect("write");
}

/// A bare client that asks for `block`'s lease, as a viewer would; the
/// connection, kept open, and the request's answer.
fn ask_for_lease(socket: &Path, block: &str) -> (UnixStream, Message) {
    let mut stream = UnixStream::connect(socket).expect("connect");
    let mut buf = Vec::new();
    let hello = Message::Hello {
        lazy_images: false,
        version: None,
        features: Features::LEASE_REQUESTS,
        resume: None,
        takeover: None,
    };
    send(&mut stream, &hello);
    assert!(matches!(
        next(&mut stream, &mut buf),
        Message::Welcome { .. }
    ));
    let block = BlockId::from_uuid(block.parse().expect("a block id"));
    send(&mut stream, &Message::RequestLease { req: 1, block });
    loop {
        // Events may come before the answer.
        let message = next(&mut stream, &mut buf);
        if matches!(message, Message::Done { .. } | Message::Failed { .. }) {
            return (stream, message);
        }
    }
}

#[test]
fn own_hears_a_viewer_ask_for_the_lease() {
    let socket = start_server();
    let window = window(&socket);
    let mut own = Own::start(&socket);
    own.send(&format!(
        r#"{{"id":1,"op":"launch","window":"{window}","input":"owner-only"}}"#
    ));
    let answer = own.answer(1);
    assert_eq!(answer.get("ok"), Some(&Value::Bool(true)), "{answer:?}");
    let block = answer["block"].as_str().expect("a block id").to_owned();

    let (_viewer, answer) = ask_for_lease(&socket, &block);
    assert!(matches!(answer, Message::Done { req: 1, .. }), "{answer:?}");
    let asked = own.until("event", "lease-requested");
    assert_eq!(asked["block"].as_str(), Some(block.as_str()));
    assert!(asked["principal"].as_str().is_some(), "{asked:?}");
}

#[test]
fn own_hears_a_viewer_re_run_an_ended_block() {
    let socket = start_server();
    let window = window(&socket);
    let mut own = Own::start(&socket);
    own.send(&format!(
        r#"{{"id":1,"op":"launch","window":"{window}","program":"/bin/sh","args":["-c","exit 0"],"hold":true}}"#
    ));
    let answer = own.answer(1);
    assert_eq!(answer.get("ok"), Some(&Value::Bool(true)), "{answer:?}");
    let block_text = answer["block"].as_str().expect("a block id").to_owned();
    let block = BlockId::from_uuid(block_text.parse().expect("a block id"));

    let mut viewer = UnixStream::connect(&socket).expect("connect");
    let mut buf = Vec::new();
    send(
        &mut viewer,
        &Message::Hello {
            lazy_images: false,
            version: None,
            features: Features::CHECKPOINT_V6
                .union(Features::BLOCK_CALL)
                .union(Features::HOLD),
            resume: None,
            takeover: None,
        },
    );
    assert!(matches!(
        next(&mut viewer, &mut buf),
        Message::Welcome { .. }
    ));
    send(&mut viewer, &Message::Attach { req: 1, block });
    send(&mut viewer, &Message::AcquireLease { req: 2, block });
    // Refused until the program is gone and its exit announced.
    let deadline = std::time::Instant::now() + PATIENCE;
    for req in 3.. {
        send(
            &mut viewer,
            &Message::BlockCall {
                req,
                block,
                method: "terminal.rerun".into(),
                args: vec![("resume".into(), rusty_mux_proto::schema::Value::Flag(true))],
            },
        );
        let answer = loop {
            match next(&mut viewer, &mut buf) {
                m @ (Message::Done { req: r, .. } | Message::Failed { req: r, .. }) if r == req => {
                    break m;
                }
                _ => {}
            }
        };
        if matches!(answer, Message::Done { .. }) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "never re-run: {answer:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let asked = own.until("event", "rerun-requested");
    assert_eq!(asked["block"].as_str(), Some(block_text.as_str()));
    assert_eq!(asked["resume"], Value::Bool(true), "{asked:?}");
    assert!(asked["principal"].as_str().is_some(), "{asked:?}");
}

/// Everything `reader` yields until its last writer closes, or `None` if
/// a writer is still open after [`PATIENCE`].
fn to_eof(reader: std::io::PipeReader) -> Option<String> {
    use std::io::Read;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let mut reader = reader;
        let _ = tx.send(reader.read_to_string(&mut text).map(|_| text));
    });
    rx.recv_timeout(PATIENCE)
        .ok()
        .map(|read| read.expect("read a pipe"))
}

fn refusal(answer: &Value) -> &str {
    assert_eq!(answer.get("ok"), Some(&Value::Bool(false)), "{answer:?}");
    answer["error"].as_str().expect("an error")
}

#[test]
fn own_launches_an_agent_with_its_environment_and_descriptors() {
    let socket = start_server();
    let window = window(&socket);
    let (first, first_w) = std::io::pipe().expect("pipe");
    let (second, second_w) = std::io::pipe().expect("pipe");
    let mut own = Own::inheriting(&socket, vec![first_w.into(), second_w.into()]);
    // The agent closes its copies and lives on; `own` is still running.
    let script =
        r#"echo \"one:$RUSTY_MUX_SOCKET:$AGENT\" >&3; echo two >&4; exec 3>&- 4>&-; sleep 30"#;
    own.send(&format!(
        r#"{{"id":1,"op":"launch","window":"{window}","program":"/bin/sh","args":["-c","{script}"],"env":{{"AGENT":"yes"}},"fds":2}}"#
    ));
    let answer = own.answer(1);
    assert_eq!(answer.get("ok"), Some(&Value::Bool(true)), "{answer:?}");
    // EOF, so neither `own` nor the server kept a copy after the launch.
    let first = to_eof(first).expect("own kept fd 3 open");
    let second = to_eof(second).expect("own kept fd 4 open");
    assert_eq!(first, "one::yes\n", "exact environment, no socket");
    assert_eq!(second, "two\n");

    own.send(&format!(
        r#"{{"id":2,"op":"launch","window":"{window}","fds":1}}"#
    ));
    let again = own.answer(2);
    assert!(
        refusal(&again).contains("descriptor 3 was already passed"),
        "{again:?}"
    );
}

#[test]
fn own_closes_its_descriptors_when_a_launch_fails() {
    let socket = start_server();
    let window = window(&socket);
    let (lock, lock_w) = std::io::pipe().expect("pipe");
    let mut own = Own::inheriting(&socket, vec![lock_w.into()]);

    // Refused here, taking nothing: fd 4 was never inherited.
    own.send(&format!(
        r#"{{"id":1,"op":"launch","window":"{window}","fds":2}}"#
    ));
    let missing = own.answer(1);
    assert!(
        refusal(&missing).contains("descriptor 4 was not inherited"),
        "{missing:?}"
    );

    // Refused by the server, which closes its copy; `own` closes its own.
    own.send(&format!(
        r#"{{"id":2,"op":"launch","window":"{window}","env":{{"RUSTY_MUX_SOCKET":"x"}},"fds":1}}"#
    ));
    let failed = own.answer(2);
    assert!(refusal(&failed).contains("env"), "{failed:?}");
    assert_eq!(to_eof(lock).as_deref(), Some(""), "own kept fd 3 open");
}

/// A server from before C78: it grants the C46 set and C77's gate, but
/// not HOLD, answers each `CreateBlock` and passes it to `seen`.
fn older_server(seen: std::sync::mpsc::Sender<Message>) -> PathBuf {
    let path = socket_path("older");
    let listener = StdListener::bind(&path).expect("bind");
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut buf = Vec::new();
        assert!(matches!(next(&mut stream, &mut buf), Message::Hello { .. }));
        let features = Features::LAUNCH
            .union(Features::OWNERSHIP)
            .union(Features::TAKEOVER)
            .union(Features::EVENT_SEQ)
            .union(Features::PROGRAM_EVENTS)
            .union(Features::INPUT_GATE);
        let welcome = Message::Welcome {
            lazy_images: false,
            features,
            client: rusty_mux_core::ClientId::from_uuid(rusty_uuid::Uuid::new_v4()),
            cursor: None,
            token: Some(rusty_uuid::Uuid::new_v4()),
            version: None,
        };
        send(&mut stream, &welcome);
        loop {
            let message = next(&mut stream, &mut buf);
            if let Message::CreateBlock { req, .. } = &message {
                let created = Some(rusty_uuid::Uuid::new_v4());
                send(&mut stream, &Message::Done { req: *req, created });
            }
            if seen.send(message).is_err() {
                return;
            }
        }
    });
    path
}

#[test]
fn own_refuses_a_held_launch_a_server_cannot_hold() {
    let (tx, seen) = std::sync::mpsc::channel();
    let socket = older_server(tx);
    let mut own = Own::start(&socket);
    let window = "00000000-0000-0000-0000-00000000000a";

    own.send(&format!(
        r#"{{"id":1,"op":"launch","window":"{window}","hold":true}}"#
    ));
    let refused = own.answer(1);
    assert_eq!(refused.get("ok"), Some(&Value::Bool(false)), "{refused:?}");
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| e.contains("cannot hold")),
        "{refused:?}"
    );

    own.launch(2, window);
    let first = seen.recv_timeout(PATIENCE).expect("a request");
    assert!(
        matches!(first, Message::CreateBlock { ref launch, .. } if !launch.hold),
        "the held launch reached the server: {first:?}"
    );
}

#[test]
fn own_refuses_a_launch_key_a_server_cannot_take_or_that_is_not_printable() {
    let (tx, seen) = std::sync::mpsc::channel();
    let socket = older_server(tx);
    let mut own = Own::start(&socket);
    let window = "00000000-0000-0000-0000-00000000000a";

    for (id, key, why) in [
        (1, "s7:g2", "cannot take a launch key"),
        (2, "a\\nb", "printable"),
    ] {
        own.send(&format!(
            r#"{{"id":{id},"op":"launch","window":"{window}","key":"{key}"}}"#
        ));
        let refused = own.answer(id);
        assert_eq!(refused.get("ok"), Some(&Value::Bool(false)), "{refused:?}");
        assert!(
            refused["error"].as_str().is_some_and(|e| e.contains(why)),
            "{refused:?}"
        );
    }

    own.launch(3, window);
    let first = seen.recv_timeout(PATIENCE).expect("a request");
    assert!(
        matches!(first, Message::CreateBlock { ref launch, .. } if launch.key.is_none()),
        "a keyed launch reached the server: {first:?}"
    );
}

#[test]
fn launch_key_finds_the_block_a_keyed_launch_made_and_whether_it_exited() {
    let socket = start_server();
    let window = window(&socket);
    let mut own = Own::start(&socket);
    own.send(&format!(
        r#"{{"id":1,"op":"launch","window":"{window}","program":"/bin/sh","args":["-c","exit 0"],"hold":true,"key":"7:1:1"}}"#
    ));
    let made = own.answer(1);
    assert_eq!(made.get("ok"), Some(&Value::Bool(true)), "{made:?}");
    let block = made["block"].as_str().expect("a block id").to_owned();

    // The held block's program exits, and the key still names it.
    let deadline = std::time::Instant::now() + PATIENCE;
    let found = loop {
        let line = Value::parse(&ok(&socket, &["--json", "launch-key", "7:1:1"])).expect("json");
        if line["state"].as_str() == Some("exited") || std::time::Instant::now() > deadline {
            break line;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert_eq!(found["block"].as_str(), Some(block.as_str()), "{found:?}");
    assert_eq!(found["state"].as_str(), Some("exited"), "{found:?}");

    // A key nobody used is a plain absence on a server that offers keys.
    let none = Value::parse(&ok(&socket, &["--json", "launch-key", "7:1:2"])).expect("json");
    assert!(
        none["block"].is_null() && none["state"].is_null(),
        "{none:?}"
    );
}

#[test]
fn launch_key_fails_on_a_server_that_offers_no_keys_rather_than_say_none() {
    let (tx, _seen) = std::sync::mpsc::channel();
    let socket = older_server(tx);
    let out = ctl(&socket, &["--json", "launch-key", "7:1:1"]);
    assert!(!out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("does not offer launch keys"),
        "{out:?}"
    );
    assert!(out.stdout.is_empty(), "{out:?}");
}
