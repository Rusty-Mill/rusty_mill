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

#[test]
#[cfg(feature = "lazy-images")]
fn a_lazy_client_gets_shapes_and_placements_without_pixels() {
    let path = start_server();
    let mut a = Client::connect(&path);
    let block = block_for(&mut a);
    a.input(block, DRAW);
    a.wait_for(block, "DRAWN2");

    let features = Features::CHECKPOINT_V6.union(Features::IMAGES);
    let mut full = Client::connect_with(&path, features, None);
    assert!(!full.lazy_images);
    full.request(|req| Message::Attach { req, block });
    full.wait_ready(block);
    assert_eq!(full.image_store(block), (1, 0));

    let mut lazy = Client::connect_lazy(&path, features);
    assert!(lazy.lazy_images, "granted with IMAGES");
    lazy.request(|req| Message::Attach { req, block });
    lazy.wait_ready(block);
    assert_eq!(lazy.image_store(block), (0, 1));
    assert_eq!(lazy.placements(block), 1);
    assert_eq!(lazy.text(block), full.text(block), "same cells");
}

#[cfg(feature = "lazy-images")]
fn find(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Live output reaches a pixel-free client with the pixels cut out, and what
/// the program drew still lands where it does for everyone else (C53 S2b).
#[test]
#[cfg(feature = "lazy-images")]
fn live_images_reach_a_lazy_client_as_shapes_and_placements() {
    let path = start_server();
    let mut a = Client::connect(&path);
    let block = block_for(&mut a);
    let features = Features::CHECKPOINT_V6.union(Features::IMAGES);
    let mut lazy = Client::connect_lazy(&path, features);
    lazy.request(|req| Message::Attach { req, block });
    lazy.wait_ready(block);
    let mut full = Client::connect_with(&path, features, None);
    full.request(|req| Message::Attach { req, block });
    full.wait_ready(block);

    a.input(block, DRAW);
    lazy.wait_for(block, "DRAWN2");
    full.wait_for(block, "DRAWN2");
    assert_eq!(full.image_store(block), (1, 0));
    assert_eq!(lazy.image_store(block), (0, 1), "a shape, no pixels");
    assert_eq!(lazy.placements(block), full.placements(block));
    // The half-block cells a placement leaves are drawn from pixels, which
    // the lazy client does not have: the picture itself covers them.
    let bare = |t: String| t.replace(['\u{2580}', '\u{2584}'], "");
    assert_eq!(lazy.text(block), bare(full.text(block)), "same text");
    // The echoed command line holds the payload as typed; the program's
    // own escape sequence holds it only after the `;`, before the ST.
    let sent = |c: &Client| find(c.output(block), b";AAAA\x1b\\");
    assert!(sent(&full), "the full stream has the payload");
    assert!(!sent(&lazy), "no payload on the lazy stream");

    // A later attach, with the image already drawn, agrees with the live one.
    let mut late = Client::connect_lazy(&path, features);
    late.request(|req| Message::Attach { req, block });
    late.wait_ready(block);
    assert_eq!(late.image_store(block), (0, 1));
    assert_eq!(late.placements(block), lazy.placements(block));
}

/// Until negotiation is enabled (C53 S2b part 2), asking for lazy images,
/// with `IMAGES`, gets the full checkpoint every other client gets.
#[test]
#[cfg(not(feature = "lazy-images"))]
fn a_lazy_ask_gets_the_full_checkpoint_while_negotiation_is_off() {
    let path = start_server();
    let mut a = Client::connect(&path);
    let block = block_for(&mut a);
    a.input(block, DRAW);
    a.wait_for(block, "DRAWN2");

    let features = Features::CHECKPOINT_V6.union(Features::IMAGES);
    let mut asked = Client::connect_lazy(&path, features);
    assert!(!asked.lazy_images, "not granted");
    asked.request(|req| Message::Attach { req, block });
    asked.wait_ready(block);
    assert_eq!(asked.image_store(block), (1, 0), "pixels ride as always");
    assert_eq!(asked.placements(block), 1, "IMAGES still gives placements");
}

#[test]
fn a_lazy_ask_without_images_is_not_granted_and_changes_nothing() {
    let path = start_server();
    let mut a = Client::connect(&path);
    let block = block_for(&mut a);
    a.input(block, DRAW);
    a.wait_for(block, "DRAWN2");

    let mut asked = Client::connect_lazy(&path, Features::CHECKPOINT_V6);
    assert!(!asked.lazy_images);
    asked.request(|req| Message::Attach { req, block });
    asked.wait_ready(block);
    // Not granted: the plain checkpoint it always got, store and all.
    assert_eq!(asked.image_store(block), (1, 0));
    assert_eq!(asked.placements(block), 0);
}

#[test]
#[cfg(feature = "lazy-images")]
fn a_lazy_client_with_background_history_decodes_too() {
    let path = start_server();
    let mut a = Client::connect(&path);
    let block = block_for(&mut a);
    a.input(block, DRAW);
    a.wait_for(block, "DRAWN2");

    let features = Features::CHECKPOINT_V6
        .union(Features::BACKGROUND_HISTORY)
        .union(Features::IMAGES);
    let mut lazy = Client::connect_lazy(&path, features);
    lazy.request(|req| Message::Attach { req, block });
    lazy.wait_ready(block);
    assert_eq!(lazy.image_store(block), (0, 1));
}

use rusty_mux_core::BlockId;
use rusty_mux_proto::schema::Value;

const READ: Features = Features::CHECKPOINT_V6.union(Features::BLOCK_CALL);

fn blob(client: &mut Client, block: BlockId, args: &[(&str, u32)]) -> Message {
    let args = args
        .iter()
        .map(|(n, v)| ((*n).to_owned(), Value::Lines(*v)))
        .collect();
    let mut answer = client.answer(move |req| Message::BlockCall {
        req,
        block,
        method: "terminal.blob-read".into(),
        args,
    });
    assert_eq!(answer.len(), 1, "{answer:?}");
    answer.remove(0)
}

fn text(message: Message) -> String {
    match message {
        Message::Text { text, .. } => text,
        other => panic!("expected Text, got {other:?}"),
    }
}

#[test]
fn blob_read_pages_the_image_and_refuses_what_is_not_there() {
    let path = start_server();
    let mut a = Client::connect_with(&path, READ, None);
    let block = block_for(&mut a);
    a.input(block, DRAW);
    a.wait_for(block, "DRAWN2");

    // 8 header bytes (1 x 1), then one opaque black pixel.
    let whole = text(blob(&mut a, block, &[("image", 7), ("offset", 0)]));
    let (size, body) = whole.split_once('\n').expect("size line");
    assert_eq!(size, "12");
    let all = rusty_base64::decode_standard(body).expect("base64");
    assert_eq!(all, [1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 255]);

    let mut paged = Vec::new();
    for offset in [0, 5, 10] {
        let page = text(blob(
            &mut a,
            block,
            &[("image", 7), ("offset", offset), ("length", 5)],
        ));
        let (_, body) = page.split_once('\n').expect("size line");
        paged.extend(rusty_base64::decode_standard(body).expect("base64"));
    }
    assert_eq!(paged, all);
    let past = text(blob(&mut a, block, &[("image", 7), ("offset", 99)]));
    assert_eq!(past, "12\n");

    assert!(matches!(
        blob(&mut a, block, &[("image", 8), ("offset", 0)]),
        Message::Failed { .. }
    ));
}

#[test]
fn blob_read_needs_no_bit_and_a_missing_method_says_so() {
    let path = start_server();
    // Placements and blob reads are separate: the reader asks for no IMAGES.
    let mut reader = Client::connect_with(&path, READ, None);
    let block = block_for(&mut reader);
    reader.input(block, DRAW);
    reader.wait_for(block, "DRAWN2");
    let whole = text(blob(&mut reader, block, &[("image", 7), ("offset", 0)]));
    assert!(whole.starts_with("12\n"), "{whole}");
    // How a client finds out a server lacks a method (an S2-only server
    // lacks this one): it answers `MethodNotFound`, which a client treats as
    // "no image reads here".
    let mut answer = reader.answer(move |req| Message::BlockCall {
        req,
        block,
        method: "terminal.no-such-method".into(),
        args: Vec::new(),
    });
    assert!(
        matches!(
            answer.remove(0),
            Message::Failed {
                code: Some(rusty_mux_proto::Code::MethodNotFound),
                ..
            }
        ),
        "a missing method must say so"
    );
}
