//! Idle blocks are parked (C22) and woken by use: after `--park-after`
//! with no activity a block's screen is gone from memory, and a call, input
//! or output finds the screen as it was. Each test waits, with a deadline,
//! until the server has parked a block before it uses it.

mod common;

use std::sync::Mutex;
use std::time::{Duration, Instant};

use common::{Client, block_for, shell, start_server_with};
use rusty_mux_core::BlockId;
use rusty_mux_proto::schema::Value;
use rusty_mux_proto::{Features, Message};
use rusty_mux_server::{Config, parks_so_far};

const FEATURES: Features = Features::CHECKPOINT_V6
    .union(Features::INSPECT)
    .union(Features::BLOCK_CALL)
    .union(Features::TERMINAL_FIND);

const PARK_AFTER: Duration = Duration::from_millis(300);

/// The park count is per process, so the tests take turns.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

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

/// Waits until a block has been parked since `before`; fails after a
/// deadline, so a timer that never parks cannot pass.
fn wait_for_park(before: u64) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while parks_so_far() == before {
        assert!(Instant::now() < deadline, "no block was parked in time");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn parking_shell() -> Config {
    Config {
        park_after: Some(PARK_AFTER),
        ..shell()
    }
}

#[test]
fn a_block_idle_past_park_after_still_answers_and_keeps_typing() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let path = start_server_with(parking_shell());
    let mut client = Client::connect_with(&path, FEATURES, None);
    let block = block_for(&mut client);
    client.input(block, b"echo FIRST21\r");
    client.wait_for(block, "FIRST21");

    let before = parks_so_far();
    wait_for_park(before);
    assert!(
        found(&mut client, block, "FIRST21"),
        "the call woke the block"
    );

    let before = parks_so_far();
    wait_for_park(before);
    client.input(block, b"echo SECOND22\r");
    client.wait_for(block, "SECOND22");
    assert!(found(&mut client, block, "FIRST21"), "the old text is kept");
    assert!(found(&mut client, block, "SECOND22"));
}

#[test]
fn a_second_client_calling_a_parked_block_gets_its_screen() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let path = start_server_with(parking_shell());
    let mut first = Client::connect_with(&path, FEATURES, None);
    let block = block_for(&mut first);
    first.input(block, b"echo KEPT33\r");
    first.wait_for(block, "KEPT33");
    wait_for_park(parks_so_far());

    let mut second = Client::connect_with(&path, FEATURES, None);
    assert!(found(&mut second, block, "KEPT33"));
}
