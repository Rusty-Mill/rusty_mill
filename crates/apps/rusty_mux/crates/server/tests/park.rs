//! Idle blocks are parked (C22) and woken by use: after `--park-after`
//! with no activity a block's screen is gone from memory, and a call, input
//! or output finds the screen as it was.

#![cfg(target_os = "linux")]

mod common;

use std::time::Duration;

use common::{Client, block_for, shell, start_server_with};
use rusty_mux_core::BlockId;
use rusty_mux_proto::schema::Value;
use rusty_mux_proto::{Features, Message};
use rusty_mux_server::Config;

const FEATURES: Features = Features::CHECKPOINT_V6
    .union(Features::INSPECT)
    .union(Features::BLOCK_CALL)
    .union(Features::TERMINAL_FIND);

const PARK_AFTER: Duration = Duration::from_millis(300);

fn found(client: &mut Client, block: BlockId, query: &str) -> bool {
    let args = vec![("query".to_owned(), Value::Text(query.to_owned()))];
    let mut answer = client.answer(move |req| Message::BlockCall {
        req,
        block,
        method: "terminal.find".to_owned(),
        args,
    });
    match answer.remove(0) {
        Message::Text { text, .. } => !text.is_empty(),
        other => panic!("terminal.find: {other:?}"),
    }
}

#[test]
fn a_block_idle_past_park_after_still_answers_and_keeps_typing() {
    let path = start_server_with(Config {
        park_after: Some(PARK_AFTER),
        ..shell()
    });
    let mut client = Client::connect_with(&path, FEATURES, None);
    let block = block_for(&mut client);
    client.input(block, b"echo FIRST$((20+1))\r");
    client.wait_for(block, "FIRST21");

    // Long enough for several park passes (a quarter of PARK_AFTER each).
    std::thread::sleep(PARK_AFTER * 5);
    assert!(
        found(&mut client, block, "FIRST21"),
        "the call woke the block"
    );

    std::thread::sleep(PARK_AFTER * 5);
    client.input(block, b"echo SECOND$((20+2))\r");
    client.wait_for(block, "SECOND22");
    assert!(found(&mut client, block, "FIRST21"), "the old text is kept");
    assert!(found(&mut client, block, "SECOND22"));
}

#[test]
fn a_second_client_calling_a_parked_block_gets_its_screen() {
    let path = start_server_with(Config {
        park_after: Some(PARK_AFTER),
        ..shell()
    });
    let mut first = Client::connect_with(&path, FEATURES, None);
    let block = block_for(&mut first);
    first.input(block, b"echo KEPT$((30+3))\r");
    first.wait_for(block, "KEPT33");
    std::thread::sleep(PARK_AFTER * 5);

    let mut second = Client::connect_with(&path, FEATURES, None);
    assert!(found(&mut second, block, "KEPT33"));
}
