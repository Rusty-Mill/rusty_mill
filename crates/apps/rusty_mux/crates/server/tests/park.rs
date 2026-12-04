//! Idle blocks are parked (C22) and woken by use: after `--park-after`
//! with no activity a block's screen is gone from memory, and a call, input
//! or output finds the screen as it was. These run the whole server over a
//! socket; that a block really parks is checked inside the crate
//! (`state::regression::a_running_timer_parks_the_target_block`).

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

/// A command whose output, unlike its echo, holds `done`: the shell
/// computes the number, so the marker appears only if the program ran.
fn typed(word: &str, a: u32, b: u32) -> (Vec<u8>, String) {
    let sum = a + b;
    let line = if cfg!(windows) {
        format!("for /l %i in ({sum},1,{sum}) do @echo {word}%i\r")
    } else {
        format!("echo {word}$(({a}+{b}))\r")
    };
    (line.into_bytes(), format!("{word}{sum}"))
}

fn parking_shell() -> Config {
    Config {
        park_after: Some(PARK_AFTER),
        ..shell()
    }
}

#[test]
fn a_block_idle_past_park_after_still_answers_and_keeps_typing() {
    let path = start_server_with(parking_shell());
    let mut client = Client::connect_with(&path, FEATURES, None);
    let block = block_for(&mut client);
    let (line, first) = typed("FIRST", 20, 1);
    client.input(block, &line);
    client.wait_for(block, &first);

    // Long enough for several park passes (a quarter of PARK_AFTER each);
    // that the pass parks is checked inside the crate, where it is visible.
    std::thread::sleep(PARK_AFTER * 5);
    assert!(found(&mut client, block, &first), "the call woke the block");

    std::thread::sleep(PARK_AFTER * 5);
    let (line, second) = typed("SECOND", 20, 2);
    client.input(block, &line);
    client.wait_for(block, &second);
    assert!(found(&mut client, block, &first), "the old text is kept");
    assert!(found(&mut client, block, &second));
}

#[test]
fn a_second_client_calling_a_parked_block_gets_its_screen() {
    let path = start_server_with(parking_shell());
    let mut first = Client::connect_with(&path, FEATURES, None);
    let block = block_for(&mut first);
    let (line, kept) = typed("KEPT", 30, 3);
    first.input(block, &line);
    first.wait_for(block, &kept);
    std::thread::sleep(PARK_AFTER * 5);

    let mut second = Client::connect_with(&path, FEATURES, None);
    assert!(found(&mut second, block, &kept));
}
