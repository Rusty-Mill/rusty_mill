//! C15 W4: the web client's core (`rusty_mux_web::View`, the code the wasm
//! module runs) against a real server, beside a native client. It sees the
//! screen the other client sees, and a reconnect keeps its client and
//! catches up. The WebSocket and the token are C56's, tested in ws.rs; the
//! bytes after them are these.

#![cfg(target_os = "linux")]

mod common;

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::Instant;

use common::{Client, PATIENCE, block_for, connect, read_again, run_and_wait, start_server};
use rusty_mux_core::{BlockId, Size};
use rusty_mux_proto::Message;
use rusty_mux_web::{CELL_WORDS, View};

/// A `View` pumped over a socket, as the page pumps it over a WebSocket.
struct Web {
    stream: UnixStream,
    view: View,
}

impl Web {
    fn open(path: &std::path::Path, block: BlockId, resume: Option<([u8; 16], [u8; 16])>) -> Self {
        let stream = connect(path).expect("connect");
        stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
        let mut view = View::default();
        view.start_with(*block.uuid().as_bytes(), resume)
            .expect("start");
        let mut web = Self { stream, view };
        web.flush();
        web
    }

    fn flush(&mut self) {
        self.stream.write_all(self.view.outgoing()).expect("write");
        self.view.sent();
    }

    /// Reads until the screen shows `needle`; its text.
    fn wait_for(&mut self, needle: &str) -> String {
        self.wait_until(needle, |text| text.contains(needle))
    }

    /// Reads until the screen shows `marker`'s output and the prompt after it.
    fn wait_settled(&mut self, marker: &str) -> String {
        self.wait_until(marker, |text| settled(text, marker))
    }

    /// Reads until `ready` holds of the screen's text; that text. `what` names
    /// the wait when it times out.
    fn wait_until(&mut self, what: &str, ready: impl Fn(&str) -> bool) -> String {
        let start = Instant::now();
        loop {
            let text = self.text();
            if ready(&text) {
                return text;
            }
            assert!(start.elapsed() < PATIENCE, "{what:?} never showed:\n{text}");
            let mut chunk = [0u8; 65536];
            let n = read_again(&mut self.stream, &mut chunk).expect("read");
            assert!(n > 0, "the server closed the connection");
            self.view.push(&chunk[..n]).expect("push");
            self.flush();
        }
    }

    /// Reads until the screen is `cols` x `rows`.
    fn wait_for_size(&mut self, cols: usize, rows: usize) {
        let start = Instant::now();
        while self.view.size() != (cols, rows) {
            assert!(
                start.elapsed() < PATIENCE,
                "never became {cols}x{rows}, is {:?}",
                self.view.size()
            );
            let mut chunk = [0u8; 65536];
            let n = read_again(&mut self.stream, &mut chunk).expect("read");
            assert!(n > 0, "the server closed the connection");
            self.view.push(&chunk[..n]).expect("push");
            self.flush();
        }
    }

    /// The screen's rows as text, trailing blanks trimmed.
    fn text(&mut self) -> String {
        let (cols, rows) = self.view.size();
        let cells = self.view.cells();
        (0..rows)
            .map(|y| {
                let row: String = (0..cols)
                    .map(|x| cells[(y * cols + x) * CELL_WORDS])
                    .map(|cp| char::from_u32(cp).filter(|c| *c != '\0').unwrap_or(' '))
                    .collect();
                row.trim_end().to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn trimmed(text: &str) -> String {
    let mut rows: Vec<_> = text.lines().map(str::trim_end).collect();
    while rows.last() == Some(&"") {
        rows.pop();
    }
    rows.join("\n")
}

/// Whether `text` shows `marker` as the end of a row (the shell may print its
/// prompt before the output on the same row) with the next prompt on the row
/// below. A command's output and the prompt after it reach a client
/// in separate reads, so a screen compared at the output alone can differ by
/// that prompt.
fn settled(text: &str, marker: &str) -> bool {
    let rows: Vec<_> = trimmed(text).lines().map(str::to_owned).collect();
    rows.len() >= 2 && rows[rows.len() - 2].ends_with(marker)
}

/// Reads the owner until its screen is [`settled`] after `marker`.
fn settle_owner(owner: &mut Client, block: BlockId, marker: &str) {
    let start = Instant::now();
    while !settled(&owner.text(block), marker) {
        assert!(
            start.elapsed() < PATIENCE,
            "the owner's screen never settled after {marker:?}:\n{}",
            owner.text(block)
        );
        owner.recv();
    }
}

#[test]
fn a_screen_is_settled_only_once_the_prompt_follows_the_output() {
    let echo = "echo MARK$((1*2))";
    assert!(settled(&format!("$ {echo}\nMARK2\n$\n\n"), "MARK2"));
    assert!(
        settled(&format!("# {echo}\nMARK2\n# "), "MARK2"),
        "any prompt"
    );
    assert!(
        settled(&format!("{echo}\n# MARK2\n#\n\n"), "MARK2"),
        "prompt before output"
    );
    assert!(
        !settled(&format!("$ {echo}\nMARK2\n\n"), "MARK2"),
        "no prompt yet"
    );
    assert!(!settled(&format!("$ {echo}\n"), "MARK2"), "no output yet");
}

#[test]
fn the_web_view_converges_with_a_native_client_and_survives_a_reconnect() {
    let path = start_server();
    let mut owner = Client::connect(&path);
    let block = block_for(&mut owner);
    let first = run_and_wait(&mut owner, block, 1);
    settle_owner(&mut owner, block, &first);

    let mut web = Web::open(&path, block, None);
    let seen = web.wait_settled(&first);
    assert_eq!(
        trimmed(&seen),
        trimmed(&owner.text(block)),
        "same screen at attach"
    );

    // Live output reaches both.
    let second = run_and_wait(&mut owner, block, 2);
    settle_owner(&mut owner, block, &second);
    let seen = web.wait_settled(&second);
    assert_eq!(
        trimmed(&seen),
        trimmed(&owner.text(block)),
        "same screen after output"
    );

    // The connection drops (D44 grace); the page reconnects with what the
    // last Welcome gave, and is the same client.
    let (client, token) = web.view.takeover().expect("a token");
    drop(web);
    let third = run_and_wait(&mut owner, block, 3);
    settle_owner(&mut owner, block, &third);
    let mut web = Web::open(&path, block, Some((client, token)));
    let seen = web.wait_settled(&third);
    assert!(web.view.resumed(), "the same client came back");
    assert_eq!(web.view.takeover().map(|t| t.0), Some(client));
    assert_ne!(
        web.view.takeover().map(|t| t.1),
        Some(token),
        "a fresh token"
    );
    assert_eq!(
        trimmed(&seen),
        trimmed(&owner.text(block)),
        "same screen after reconnect"
    );
}

#[test]
fn the_web_view_follows_a_resize_and_resizes_when_it_holds_the_lease() {
    let path = start_server();
    let mut owner = Client::connect(&path);
    let block = block_for(&mut owner);
    let first = run_and_wait(&mut owner, block, 1);
    let mut web = Web::open(&path, block, None);
    web.wait_for(&first);
    let (cols, rows) = web.view.size();

    // Another client's resize reaches the page; the page may not resize
    // while the owner holds the lease, and does not ask for it.
    assert!(!web.view.resize(60, 10).expect("resize"), "no lease");
    owner.request(|req| Message::Resize {
        req,
        block,
        size: Size::new(50, 12).expect("size"),
    });
    web.wait_for_size(50, 12);
    assert_ne!((cols, rows), (50, 12));

    // With the lease it resizes the block for everyone.
    owner.request(|req| Message::ReleaseLease { req, block });
    web.view.input(b"echo held\r").expect("input");
    web.flush();
    web.wait_for("held");
    assert!(web.view.resize(60, 10).expect("resize"));
    web.flush();
    web.wait_for_size(60, 10);
}
