//! The recent API calls (C67): `api-history` lists them, newest last, with
//! the caller, the method, the result and a time, and never a body.

#![cfg(target_os = "linux")]

mod common;

use common::{Client, start_server};
use rusty_mux_proto::{Features, Message};

const HISTORY: Features = Features::CHECKPOINT_V6
    .union(Features::EVENT_SEQ)
    .union(Features::INSPECT)
    .union(Features::LABELS)
    .union(Features::API_HISTORY);

fn history(client: &mut Client) -> String {
    match client.answer(|req| Message::ApiHistory { req }).as_slice() {
        [Message::Text { text, .. }, ..] => text.clone(),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn the_history_names_each_call_its_caller_and_its_result() {
    let path = start_server();
    let mut me = Client::connect_with(&path, HISTORY, None);
    me.answer(|req| Message::List { req });
    me.answer(|req| Message::Whoami { req });
    let text = history(&mut me);
    let uid = rusty_libc::process::geteuid();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.len() >= 2, "{text}");
    assert!(lines[0].contains(&format!(" uid:{uid} List ok ")), "{text}");
    // Whoami needs a feature this client did not ask for: refused, and said so.
    assert!(lines[1].contains(" Whoami refused "), "{text}");
    assert!(lines[0].ends_with("us"), "{text}");
}

/// Typing and block text never reach the ring: not as a body, and not as a
/// line of their own.
#[test]
fn the_history_keeps_no_bodies() {
    let path = start_server();
    let mut me = Client::connect_with(&path, HISTORY, None);
    me.answer(|req| Message::Input {
        req,
        block: rusty_mux_core::BlockId::from_uuid(rusty_uuid::Uuid::new_v4()),
        data: b"hunter2-secret".to_vec(),
    });
    let text = history(&mut me);
    assert!(!text.contains("hunter2"), "{text}");
    assert!(!text.contains("Input"), "{text}");
}
