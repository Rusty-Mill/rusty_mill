//! Image placements in the attach checkpoint (C53 S2): a client that asks for
//! `IMAGES` gets where each Kitty image sits; one that does not gets the
//! checkpoint it always got.

#![cfg(target_os = "linux")]

mod common;

use common::{Client, block_for, start_server};
use rusty_mux_proto::{Features, Message};

/// A one-pixel RGB image, transmitted and placed, then a marker.
const DRAW: &[u8] = b"printf '\\033_Ga=T,i=7,f=24,s=1,v=1;AAAA\\033\\\\'; echo DRAWN$((1+1))\r";

#[test]
fn placements_ride_only_to_a_client_that_asked() {
    let path = start_server();
    let mut a = Client::connect(&path);
    let block = block_for(&mut a);
    a.input(block, DRAW);
    a.wait_for(block, "DRAWN2");

    let mut plain = Client::connect(&path);
    plain.request(|req| Message::Attach { req, block });
    plain.wait_ready(block);
    assert_eq!(plain.placements(block), 0);

    let mut asked =
        Client::connect_with(&path, Features::CHECKPOINT_V6.union(Features::IMAGES), None);
    asked.request(|req| Message::Attach { req, block });
    asked.wait_ready(block);
    assert_eq!(asked.placements(block), 1);
    // Same screen either way: the half-block cells stay.
    assert_eq!(plain.text(block), asked.text(block));
}

#[test]
fn placements_ride_with_background_history_too() {
    let path = start_server();
    let mut a = Client::connect(&path);
    let block = block_for(&mut a);
    a.input(block, DRAW);
    a.wait_for(block, "DRAWN2");

    let features = Features::CHECKPOINT_V6
        .union(Features::BACKGROUND_HISTORY)
        .union(Features::IMAGES);
    let mut asked = Client::connect_with(&path, features, None);
    asked.request(|req| Message::Attach { req, block });
    asked.wait_ready(block);
    assert_eq!(asked.placements(block), 1);
}
