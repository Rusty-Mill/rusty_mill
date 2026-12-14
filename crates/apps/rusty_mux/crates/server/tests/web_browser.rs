//! C15 W5: the web page in a real Chromium against a real `--wss` server,
//! beside a native client. The page's engine (`rusty_mux_web.wasm`) shows
//! what the native client shows: at attach, after output and after a
//! dropped connection; and a guest sees the session only once its owner
//! shares it. `tests/web_view.rs` checks the same bytes without a browser,
//! a socket carrying WebSocket frames or the page's own JS.
//!
//! Needs node, the `playwright` package with a Chromium and the wasm build
//! (see the `rusty-mux-web-wasm` CI job), so it is `ignore`d by default:
//! `cargo test -p rusty_mux_server --test web_browser -- --ignored`.
//! `RUSTY_MUX_WEB_WASM` names the wasm file if it is not in `target/`.

#![cfg(target_os = "linux")]

mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use common::wss::{self, TOKEN};
use common::{Client, new_block, run_and_wait};
use rusty_mux_core::{BlockId, ClientId, SessionId};
use rusty_mux_proto::{Features, Message};
use serde_json::Value;

/// The longest the page may take to answer one command. The script's own
/// waits are shorter (20 s); this bounds a page that hangs outright.
const ANSWER: Duration = Duration::from_secs(60);

/// The browser script, driven line by line.
struct Page {
    child: Child,
    stdin: ChildStdin,
    /// The script's output lines, read on a thread so a wait can time out.
    lines: Receiver<String>,
}

impl Page {
    fn open(wss: std::net::SocketAddr, block: BlockId) -> Self {
        let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/tests");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../..");
        let wasm = std::env::var_os("RUSTY_MUX_WEB_WASM").map_or_else(
            || root.join("target/wasm32-unknown-unknown/release/rusty_mux_web.wasm"),
            PathBuf::from,
        );
        let token: String = TOKEN.iter().map(|b| format!("{b:02x}")).collect();
        let mut child = Command::new("node")
            .arg(web.join("convergence.mjs"))
            .args([wasm.as_os_str(), format!("wss://{wss}").as_ref()])
            .args([block.uuid().to_string(), token])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("node (run `npm ci` in crates/web/tests first)");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let (send, lines) = channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            stdin,
            lines,
        }
    }

    /// Sends a command; the answer's field `key`, or the script's error.
    fn ask(&mut self, command: &str, key: &str) -> String {
        writeln!(self.stdin, "{command}").expect("send");
        let line = match self.lines.recv_timeout(ANSWER) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => {
                let _ = self.child.kill(); // Drop reaps it
                panic!("the page gave no answer to {command:?} in {ANSWER:?}");
            }
            Err(RecvTimeoutError::Disconnected) => {
                panic!("the page script ended without answering {command:?}")
            }
        };
        let answer: Value = serde_json::from_str(&line)
            .unwrap_or_else(|_| panic!("{command:?}: not an answer: {line:?}"));
        if let Some(error) = answer.get("error") {
            panic!("{command}: {error}");
        }
        answer
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The screen's rows without trailing blanks and without a lone shell prompt
/// on the last row: the prompt follows the command's output by a moment, so
/// whether a client has drawn it yet is a race this test does not judge.
fn trimmed(text: &str) -> String {
    let mut rows: Vec<_> = text.lines().map(str::trim_end).collect();
    while rows.last() == Some(&"") {
        rows.pop();
    }
    if matches!(rows.last(), Some(&"#" | &"$")) {
        rows.pop();
    }
    rows.join("\n")
}

#[test]
#[ignore = "needs node, playwright with Chromium and the wasm build; run by the rusty-mux-web-wasm CI job"]
fn the_page_shows_what_a_native_client_shows() {
    let dir = wss::scratch();
    let server = wss::start(&dir, "token:laptop\n");
    let features = Features::CHECKPOINT_V6.union(Features::SHARING);
    let mut owner = Client::connect_with(&server.socket, features, None);
    let session = SessionId::from_uuid(
        owner
            .request(|req| Message::CreateSession {
                req,
                name: "s".into(),
            })
            .expect("session"),
    );
    let window = rusty_mux_core::WindowId::from_uuid(
        owner
            .request(|req| Message::CreateWindow {
                req,
                session,
                name: "w".into(),
            })
            .expect("window"),
    );
    let block = new_block(&mut owner, window);
    owner.request(|req| Message::Attach { req, block });
    owner.request(|req| Message::AcquireLease { req, block });
    let first = run_and_wait(&mut owner, block, 1);

    let mut page = Page::open(server.addr, block);

    // A token guest sees nothing until the owner shares the session (C14).
    let guest: rusty_uuid::Uuid = page.ask("refused", "client").parse().expect("client id");
    let answers = owner.answer(|req| Message::ShareSession {
        req,
        session,
        client: ClientId::from_uuid(guest),
        until: now_ms() + 120_000,
    });
    assert!(
        matches!(answers.as_slice(), [Message::Done { .. }]),
        "{answers:?}"
    );
    page.ask("retry", "");

    let seen = page.ask(&format!("wait {first}"), "screen");
    assert_eq!(
        trimmed(&seen),
        trimmed(&owner.text(block)),
        "same screen at attach"
    );

    let second = run_and_wait(&mut owner, block, 2);
    let seen = page.ask(&format!("wait {second}"), "screen");
    assert_eq!(
        trimmed(&seen),
        trimmed(&owner.text(block)),
        "same screen after output"
    );

    // The socket drops (D44 grace) and the browser is held offline, so its
    // retries cannot connect. The output the page misses is written, and the
    // native client has shown it, before the page may come back: what it then
    // shows was recovered, not delivered live.
    page.ask("drop", "");
    let third = run_and_wait(&mut owner, block, 3);
    assert!(
        owner.text(block).contains(&third),
        "the native client shows the output the page missed"
    );
    // The page retries every second; give it two tries to prove the gate.
    std::thread::sleep(Duration::from_millis(2100));
    assert_eq!(page.ask("opened", "n"), "1", "the page has not reattached");
    page.ask("release", "");
    let seen = page.ask(&format!("wait {third}"), "screen");
    assert_eq!(
        trimmed(&seen),
        trimmed(&owner.text(block)),
        "same screen after the reconnect"
    );
    assert_eq!(page.ask("opened", "n"), "2", "it reconnected once");

    page.ask("quit", "");
    server.finish(&dir);
}
