//! A launch's idempotency key (D691): a block carries it, a second launch
//! with the same key is refused naming that block, and only a client that
//! asked is sent the entry. Unix only: the program is `/bin/sh`.

#![cfg(unix)]

mod common;

use common::{Client, start_server, window_for};
use rusty_mux_core::{BlockId, Size};
use rusty_mux_proto::{Entry, Features, Launch, Message, Program};

const BASE: Features = Features::CHECKPOINT_V6
    .union(Features::LAUNCH)
    .union(Features::INSPECT);

fn create(client: &mut Client, key: Option<&str>) -> Vec<Message> {
    let window = window_for(client);
    let launch = Launch {
        program: Some(Program {
            command: "/bin/sh".into(),
            args: vec!["-c".into(), "sleep 30".into()],
        }),
        key: key.map(str::to_owned),
        ..Launch::default()
    };
    client.answer(|req| Message::CreateBlock {
        req,
        window,
        size: Size::new(80, 24).expect("size"),
        launch,
    })
}

fn created(answer: &[Message]) -> BlockId {
    match answer {
        [
            ..,
            Message::Done {
                created: Some(id), ..
            },
        ] => BlockId::from_uuid(*id),
        other => panic!("not created: {other:?}"),
    }
}

fn listed(client: &mut Client, block: BlockId) -> Option<String> {
    client
        .answer(|req| Message::List { req })
        .into_iter()
        .find_map(|m| match m {
            Message::Entry {
                entry: Entry::LaunchKey { block: b, key },
                ..
            } if b == block => Some(key),
            _ => None,
        })
}

#[test]
fn a_launch_key_is_listed_on_its_block() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, BASE.union(Features::LAUNCH_KEY), None);
    let block = created(&create(&mut client, Some("s7:g2")));
    assert_eq!(listed(&mut client, block).as_deref(), Some("s7:g2"));
}

#[test]
fn a_second_launch_with_the_same_key_is_refused_naming_the_block() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, BASE.union(Features::LAUNCH_KEY), None);
    let block = created(&create(&mut client, Some("s7:g2")));
    let answer = create(&mut client, Some("s7:g2"));
    assert!(
        matches!(answer.as_slice(), [Message::Failed { reason, .. }]
            if reason.contains("bad_launch(key)") && reason.contains(&block.to_string())),
        "{answer:?}"
    );
    assert_eq!(listed(&mut client, block).as_deref(), Some("s7:g2"));
}

#[test]
fn another_key_and_no_key_launch_freely() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, BASE.union(Features::LAUNCH_KEY), None);
    let first = created(&create(&mut client, Some("a")));
    let second = created(&create(&mut client, Some("b")));
    let plain = created(&create(&mut client, None));
    assert_ne!(first, second);
    assert_eq!(listed(&mut client, plain), None);
}

#[test]
fn a_launch_with_a_key_needs_the_feature() {
    let socket = start_server();
    let mut client = Client::connect_with(&socket, BASE, None);
    let answer = create(&mut client, Some("a"));
    assert!(
        matches!(answer.as_slice(), [Message::Failed { reason, .. }] if reason.contains("requires feature bits")),
        "{answer:?}"
    );
}

#[test]
fn a_client_that_did_not_ask_is_not_sent_the_entry() {
    let socket = start_server();
    let mut owner = Client::connect_with(&socket, BASE.union(Features::LAUNCH_KEY), None);
    let block = created(&create(&mut owner, Some("a")));
    let mut other = Client::connect_with(&socket, BASE, None);
    assert_eq!(listed(&mut other, block), None);
}
