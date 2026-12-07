//! Closing a window (D580): `close-window` removes it and its blocks, and
//! refuses, closing nothing, when a block in it is one the caller may not
//! close.

#![cfg(any(target_os = "linux", windows))]

mod common;

use common::{Client, start_server, window_for};
use rusty_mux_core::{BlockId, Size, WindowId};
use rusty_mux_proto::{Entry, Features, Launch, Message};

const BASE: Features = Features::CHECKPOINT_V6
    .union(Features::EVENT_SEQ)
    .union(Features::INSPECT)
    .union(Features::LABELS)
    .union(Features::LAUNCH)
    .union(Features::OWNERSHIP);
const CLOSING: Features = BASE.union(Features::CLOSE_WINDOW);

fn owned_block(client: &mut Client, window: WindowId) -> BlockId {
    let size = Size::new(80, 24).expect("size");
    let launch = Launch {
        own: true,
        ..Launch::default()
    };
    let id = client.request(|req| Message::CreateBlock {
        req,
        window,
        size,
        launch,
    });
    BlockId::from_uuid(id.expect("a block id"))
}

fn listed(client: &mut Client, window: WindowId) -> (bool, Vec<BlockId>) {
    let entries: Vec<Entry> = client
        .answer(|req| Message::List { req })
        .into_iter()
        .filter_map(|m| match m {
            Message::Entry { entry, .. } => Some(entry),
            _ => None,
        })
        .collect();
    let there = entries
        .iter()
        .any(|e| matches!(e, Entry::Window { window: w, .. } if *w == window));
    let blocks = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Block {
                block, window: w, ..
            } if *w == window => Some(*block),
            _ => None,
        })
        .collect();
    (there, blocks)
}

fn failure(client: &mut Client, window: WindowId) -> Option<String> {
    match client
        .answer(|req| Message::CloseWindow { req, window })
        .as_slice()
    {
        [Message::Failed { reason, .. }] => Some(reason.clone()),
        [Message::Done { .. }] => None,
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn closing_a_window_removes_it_and_its_blocks() {
    let path = start_server();
    let mut client = Client::connect_with(&path, CLOSING, None);
    let window = window_for(&mut client);
    let block = owned_block(&mut client, window);
    assert_eq!(listed(&mut client, window), (true, vec![block]));
    assert_eq!(failure(&mut client, window), None);
    assert_eq!(listed(&mut client, window), (false, vec![]));
    // The window is gone, so a second close is refused.
    assert!(failure(&mut client, window).is_some());
}

#[test]
fn a_window_with_a_block_the_caller_may_not_close_stays() {
    let path = start_server();
    let mut owner = Client::connect_with(&path, CLOSING, None);
    let mut peer = Client::connect_with(&path, CLOSING, None);
    let window = window_for(&mut owner);
    let block = owned_block(&mut owner, window);
    assert!(failure(&mut peer, window).is_some());
    assert_eq!(listed(&mut owner, window), (true, vec![block]));
    assert_eq!(failure(&mut owner, window), None);
}

#[test]
fn a_client_without_the_feature_is_refused() {
    let path = start_server();
    let mut client = Client::connect_with(&path, BASE, None);
    let window = window_for(&mut client);
    let reason = failure(&mut client, window).expect("refused");
    assert!(reason.contains("close-window"), "{reason}");
    assert!(listed(&mut client, window).0);
}
