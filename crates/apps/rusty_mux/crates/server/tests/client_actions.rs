//! Client actions (C44): a client tells the server what it can run, and a
//! client of the same account lists those and asks for one. The server only
//! relays: the ask is a message, never an event, so a reconnect never
//! repeats it. Another account's clients are refused in the model's
//! principal check, which one test process can't set up (the unit test in
//! the server's state covers it).

#![cfg(target_os = "linux")]

mod common;

use common::{Client, start_server};
use rusty_mux_core::ClientId;
use rusty_mux_proto::{Features, Message};

const ACTS: Features = Features::CHECKPOINT_V6
    .union(Features::EVENT_SEQ)
    .union(Features::INSPECT)
    .union(Features::LABELS)
    .union(Features::CLIENT_ACTIONS);

fn tell(client: &mut Client, names: &[&str]) -> Result<(), String> {
    let actions = names.iter().map(|n| (*n).to_owned()).collect();
    match client
        .answer(|req| Message::SetActions { req, actions })
        .last()
    {
        Some(Message::Done { .. }) => Ok(()),
        Some(Message::Failed { reason, .. }) => Err(reason.clone()),
        other => panic!("unexpected {other:?}"),
    }
}

fn list(client: &mut Client, target: ClientId) -> Result<String, String> {
    let answer = client.answer(|req| Message::ListActions {
        req,
        client: target,
    });
    match answer.as_slice() {
        [Message::Text { text, .. }, ..] => Ok(text.clone()),
        [Message::Failed { reason, .. }] => Err(reason.clone()),
        other => panic!("unexpected {other:?}"),
    }
}

fn run(client: &mut Client, target: ClientId, action: &str) -> Result<(), String> {
    let answer = client.answer(|req| Message::RunAction {
        req,
        client: target,
        action: action.to_owned(),
    });
    match answer.last() {
        Some(Message::Done { .. }) => Ok(()),
        Some(Message::Failed { reason, .. }) => Err(reason.clone()),
        other => panic!("unexpected {other:?}"),
    }
}

/// Reads until a [`Message::ActionRun`] arrives.
fn asked(client: &mut Client) -> (String, ClientId) {
    loop {
        if let Message::ActionRun { action, by } = client.recv() {
            return (action, by);
        }
    }
}

#[test]
fn a_client_lists_the_actions_another_told_and_asks_for_one() {
    let path = start_server();
    let mut window = Client::connect_with(&path, ACTS, None);
    let mut tool = Client::connect_with(&path, ACTS, None);
    assert_eq!(list(&mut tool, window.id()).as_deref(), Ok(""));
    tell(&mut window, &["zoom", "open-switcher"]).expect("told");
    assert_eq!(
        list(&mut tool, window.id()).as_deref(),
        Ok("zoom\nopen-switcher")
    );
    run(&mut tool, window.id(), "open-switcher").expect("done");
    assert_eq!(asked(&mut window), ("open-switcher".to_owned(), tool.id()));
    // Told again, the list is replaced.
    tell(&mut window, &["zoom"]).expect("told");
    assert_eq!(list(&mut tool, window.id()).as_deref(), Ok("zoom"));
    assert!(run(&mut tool, window.id(), "open-switcher").is_err());
}

#[test]
fn refused_for_an_unlisted_action_oneself_a_gone_client_and_bad_names() {
    let path = start_server();
    let mut window = Client::connect_with(&path, ACTS, None);
    let mut tool = Client::connect_with(&path, ACTS, None);
    tell(&mut window, &["zoom"]).expect("told");
    assert!(run(&mut tool, window.id(), "close").is_err(), "never told");
    let own = tool.id();
    assert!(run(&mut tool, own, "zoom").is_err(), "not itself");
    for bad in [&["Zoom"][..], &["a", "a"], &["has space"], &["a", ""]] {
        assert!(tell(&mut window, bad).is_err(), "{bad:?}");
    }
    let many: Vec<String> = (0..129).map(|n| format!("a{n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert!(tell(&mut window, &many).is_err());
    // A refusal leaves what was told before.
    assert_eq!(list(&mut tool, window.id()).as_deref(), Ok("zoom"));
    let gone = window.id();
    drop(window);
    // The server forgets a client once its connection ends.
    for _ in 0..50 {
        if list(&mut tool, gone).is_err() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("a client that left is still listed");
}

#[test]
fn a_client_without_the_bit_can_neither_ask_nor_be_asked() {
    let path = start_server();
    let mut window = Client::connect_with(&path, ACTS, None);
    let mut old = Client::connect_with(&path, Features::CHECKPOINT_V6, None);
    tell(&mut window, &["zoom"]).expect("told");
    assert!(run(&mut old, window.id(), "zoom").is_err());
    assert!(list(&mut old, window.id()).is_err());
    assert!(tell(&mut old, &["zoom"]).is_err());
    let mut tool = Client::connect_with(&path, ACTS, None);
    assert!(run(&mut tool, old.id(), "zoom").is_err());
}

#[test]
fn asks_are_rate_limited_per_sender() {
    let path = start_server();
    let mut window = Client::connect_with(&path, ACTS, None);
    let mut tool = Client::connect_with(&path, ACTS, None);
    tell(&mut window, &["zoom"]).expect("told");
    let target = window.id();
    let results: Vec<_> = (0..8).map(|_| run(&mut tool, target, "zoom")).collect();
    let allowed = results.iter().filter(|r| r.is_ok()).count();
    assert!((4..8).contains(&allowed), "{results:?}");
    assert!(results.last().expect("last").is_err());
    for _ in 0..4 {
        asked(&mut window);
    }
}
