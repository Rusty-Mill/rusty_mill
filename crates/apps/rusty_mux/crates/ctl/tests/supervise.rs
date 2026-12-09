//! `rusty-mux-ctl supervise` against a real server (card #1635, D641): a
//! re-run of an agent's block with no owner runs its command with the
//! request in the environment.

#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rusty_json::Value;
use rusty_mux_core::{BlockId, Size, WindowId};
use rusty_mux_proto::{AgentMeta, Features, Launch, Message, Program, decode, encode};
use rusty_mux_server::{Config, ConsoleHost, serve};
use rusty_tokio::io::UnixListener;
use rusty_tokio::{Builder, LocalOptions};

const PATIENCE: Duration = Duration::from_secs(20);

fn tmp(tag: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("rusty-mux-sup-{tag}-{}-{n}", std::process::id()))
}

fn start_server() -> PathBuf {
    let path = tmp("srv.sock");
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

fn ctl(socket: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_rusty-mux-ctl"))
        .env_remove("RUSTY_MUX_SOCKET")
        .arg("--socket")
        .arg(socket)
        .args(args)
        .output()
        .expect("run ctl");
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout)
        .expect("utf8")
        .trim()
        .to_owned()
}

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

/// The answer to `req`, skipping what the server sends meanwhile.
fn answer(stream: &mut UnixStream, buf: &mut Vec<u8>, req: u64) -> Message {
    loop {
        match next(stream, buf) {
            m @ (Message::Done { req: r, .. } | Message::Failed { req: r, .. }) if r == req => {
                return m;
            }
            _ => {}
        }
    }
}

/// A held agent's block for `card` that has ended, and the client that
/// launched it (which owns nothing).
fn ended_agent_block(socket: &Path, window: &str, card: &str) -> (UnixStream, Vec<u8>, BlockId) {
    let mut stream = UnixStream::connect(socket).expect("connect");
    let mut buf = Vec::new();
    send(
        &mut stream,
        &Message::Hello {
            lazy_images: false,
            version: None,
            features: Features::CHECKPOINT_V6
                .union(Features::LAUNCH)
                .union(Features::HOLD)
                .union(Features::BLOCK_CALL)
                .union(Features::AGENT_META)
                .union(Features::PROGRAM_EVENTS),
            resume: None,
            takeover: None,
        },
    );
    assert!(matches!(
        next(&mut stream, &mut buf),
        Message::Welcome { .. }
    ));
    send(
        &mut stream,
        &Message::CreateBlock {
            req: 1,
            window: WindowId::from_uuid(window.parse().expect("a window id")),
            size: Size::new(80, 24).expect("size"),
            launch: Launch {
                program: Some(Program {
                    command: "/bin/sh".into(),
                    args: vec!["-c".into(), "exit 0".into()],
                }),
                hold: true,
                agent: Some(AgentMeta {
                    agent: "claude-builder".into(),
                    role: "builder".into(),
                    card: card.into(),
                }),
                ..Launch::default()
            },
        },
    );
    let Message::Done {
        created: Some(block),
        ..
    } = answer(&mut stream, &mut buf, 1)
    else {
        panic!("not created");
    };
    let block = BlockId::from_uuid(block);
    send(&mut stream, &Message::Attach { req: 2, block });
    send(&mut stream, &Message::AcquireLease { req: 3, block });
    (stream, buf, block)
}

#[test]
fn a_re_run_with_no_owner_runs_the_supervisors_command_with_the_request() {
    let socket = start_server();
    let session = ctl(&socket, &["create-session", "--name", "s"]);
    let window = ctl(
        &socket,
        &["create-window", "--session", &session, "--name", "w"],
    );
    let done = tmp("done");
    let script = format!(
        r#"echo not-json; echo "$RUSTY_MUX_CARD:$RUSTY_MUX_RESUME:$RUSTY_MUX_BLOCK" > {}"#,
        done.display()
    );
    let mut supervisor = Command::new(env!("CARGO_BIN_EXE_rusty-mux-ctl"))
        .env_remove("RUSTY_MUX_SOCKET")
        .arg("--socket")
        .arg(&socket)
        .args(["supervise", "/bin/sh", "-c", &script])
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn");
    let mut lines = BufReader::new(supervisor.stdout.take().expect("stdout"));

    let (mut client, mut buf, block) = ended_agent_block(&socket, &window, "1635");
    // Refused until the program is gone and its exit announced; the
    // supervisor may also not have connected yet.
    let deadline = Instant::now() + PATIENCE;
    for req in 10.. {
        send(
            &mut client,
            &Message::BlockCall {
                req,
                block,
                method: "terminal.rerun".into(),
                args: vec![("resume".into(), rusty_mux_proto::schema::Value::Flag(true))],
            },
        );
        if matches!(answer(&mut client, &mut buf, req), Message::Done { .. }) {
            break;
        }
        assert!(Instant::now() < deadline, "never re-run");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut seen = Vec::new();
    loop {
        let mut line = String::new();
        assert!(lines.read_line(&mut line).expect("read") > 0, "{seen:?}");
        let event = Value::from_json_str(&line).expect("a JSON line");
        let kind = event["event"].as_str().expect("an event").to_owned();
        seen.push(kind.clone());
        assert_eq!(event["card"].as_str(), Some("1635"), "{line}");
        if kind == "rerun-finished" {
            assert_eq!(event["status"], Value::from(0_i64), "{line}");
            break;
        }
    }
    assert_eq!(seen, ["rerun-started", "rerun-finished"]);
    let text = std::fs::read_to_string(&done).expect("the command ran");
    assert_eq!(text.trim(), format!("1635:1:{block}"));
    supervisor.kill().expect("kill");
    let _ = supervisor.wait();
}

#[test]
fn supervise_without_a_command_is_a_usage_error() {
    let out = Command::new(env!("CARGO_BIN_EXE_rusty-mux-ctl"))
        .arg("supervise")
        .output()
        .expect("run");
    assert_eq!(out.status.code(), Some(2), "{out:?}");
}
