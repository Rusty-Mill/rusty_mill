//! Native round trip: the bytes a server sends decode to the same screen the
//! server holds (the wasm module runs this same code).
use rusty_mux_core::{BlockId, ClientId, Event};
use rusty_mux_proto::{Features, Message, decode, encode};
use rusty_mux_web::{Action, Button, CELL_WORDS, Lease, Modes, Tracking, View, ffi};
use rusty_term_core::{AnsiParser, Grid, checkpoint};
use rusty_uuid::Uuid;

fn block() -> BlockId {
    BlockId::from_uuid(Uuid::new_v4())
}

fn frames(b: BlockId, grid: &Grid, parser: &AnsiParser, live: &[u8]) -> Vec<u8> {
    let data = checkpoint::encode(grid, parser).expect("encode");
    let total = data.len() as u64;
    let mut out = Vec::new();
    let mut offset = 0;
    for chunk in data.chunks(100) {
        let m = Message::Checkpoint {
            block: b,
            offset,
            total,
            data: chunk.to_vec(),
        };
        out.extend(encode(&m).expect("frame"));
        offset += chunk.len() as u64;
    }
    out.extend(encode(&Message::Ready { block: b }).expect("frame"));
    let m = Message::Output {
        block: b,
        data: live.to_vec(),
    };
    out.extend(encode(&m).expect("frame"));
    out
}

fn words(grid: &Grid) -> Vec<u32> {
    (0..grid.rows)
        .flat_map(|y| grid.row_cells(y).collect::<Vec<_>>())
        .flat_map(|c| [u32::from(c.ch), c.fg, c.bg, c.flags])
        .collect()
}

fn server_screen() -> (Grid, AnsiParser) {
    let (mut grid, mut parser) = (Grid::new(20, 5), AnsiParser::new());
    parser.advance(
        &mut grid,
        b"hello \x1b[1;31mred\x1b[0m\r\nsecond \xe4\xbd\xa0",
    );
    (grid, parser)
}

#[test]
fn checkpoint_then_output_matches_the_servers_screen() {
    let (mut grid, mut parser) = server_screen();
    let bytes = frames(block(), &grid, &parser, b"\x1b[3;1Hlive \x1b[4mline");
    parser.advance(&mut grid, b"\x1b[3;1Hlive \x1b[4mline");
    // Any split of the stream gives the same screen.
    for piece in [bytes.len(), 1, 7, 64] {
        let mut view = View::default();
        for part in bytes.chunks(piece) {
            view.push(part).expect("push");
        }
        assert!(view.ready());
        assert_eq!(view.size(), (20, 5));
        assert_eq!(view.cells(), words(&grid).as_slice(), "piece {piece}");
        let cursor = view.cursor().expect("cursor");
        assert_eq!((cursor.col, cursor.row), grid.cursor);
    }
}

#[test]
fn nothing_is_drawn_before_ready_and_output_before_it_is_ignored() {
    let (grid, parser) = server_screen();
    let b = block();
    let mut view = View::default();
    let early = encode(&Message::Output {
        block: b,
        data: b"x".to_vec(),
    })
    .expect("frame");
    view.push(&early).expect("push");
    assert!(!view.ready() && view.size() == (0, 0) && view.cells().is_empty());
    view.push(&frames(b, &grid, &parser, b"")).expect("push");
    assert!(view.ready());
}

#[test]
fn bad_input_fails_for_good() {
    let (grid, parser) = server_screen();
    let mut view = View::default();
    assert!(view.push(&[0xff; 8]).is_err(), "a frame over the limit");
    assert!(
        view.push(&frames(block(), &grid, &parser, b"")).is_err(),
        "sticky"
    );
    let mut view = View::default();
    let m = Message::Checkpoint {
        block: block(),
        offset: 5,
        total: 9,
        data: vec![1],
    };
    assert!(
        view.push(&encode(&m).expect("frame")).is_err(),
        "gap in the transfer"
    );
    let mut view = View::default();
    view.push(&encode(&Message::Ready { block: block() }).expect("frame"))
        .expect_err("Ready with no checkpoint");
}

#[test]
fn the_c_abi_reaches_the_same_cells() {
    let (grid, parser) = server_screen();
    let bytes = frames(block(), &grid, &parser, b"");
    let (view, buf) = (ffi::mux_new(), ffi::mux_alloc(bytes.len()));
    unsafe {
        std::slice::from_raw_parts_mut(buf, bytes.len()).copy_from_slice(&bytes);
        assert_eq!(ffi::mux_ready(view), 0);
        assert!(ffi::mux_cells(view).is_null());
        assert_eq!(ffi::mux_push(view, buf, bytes.len()), 0);
        assert_eq!(ffi::mux_ready(view), 1);
        assert_eq!(ffi::mux_size(view), 20 << 16 | 5);
        let n = 20 * 5 * ffi::mux_cell_words();
        assert_eq!(ffi::mux_cell_words(), CELL_WORDS);
        let cells = std::slice::from_raw_parts(ffi::mux_cells(view), n);
        assert_eq!(cells, words(&grid).as_slice());
        ffi::mux_drop(view);
        ffi::mux_free(buf, bytes.len());
    }
}

#[test]
fn the_c_abi_reports_an_error() {
    let view = ffi::mux_new();
    let bad = [0xffu8; 8];
    unsafe {
        assert_eq!(ffi::mux_push(view, bad.as_ptr(), bad.len()), -1);
        let text = std::slice::from_raw_parts(ffi::mux_error(view), ffi::mux_error_len(view));
        assert!(!std::str::from_utf8(text).expect("utf8").is_empty());
        assert_eq!(ffi::mux_push(std::ptr::null_mut(), bad.as_ptr(), 8), -1);
        ffi::mux_drop(view);
    }
}

fn welcome(features: Features) -> Vec<u8> {
    let m = Message::Welcome {
        features,
        client: ClientId::from_uuid(Uuid::new_v4()),
        cursor: None,
        token: None,
        version: None,
        lazy_images: false,
    };
    encode(&m).expect("frame")
}

fn drain(view: &mut View) -> Vec<Message> {
    let mut bytes = view.outgoing().to_vec();
    view.sent();
    let mut out = Vec::new();
    while let Some((m, n)) = decode(&bytes).expect("frame") {
        out.push(m);
        bytes.drain(..n);
    }
    out
}

#[test]
fn the_attach_is_hello_then_attach_after_welcome() {
    let id = Uuid::new_v4();
    let mut view = View::default();
    view.start(*id.as_bytes()).expect("start");
    let sent = drain(&mut view);
    assert!(
        matches!(&sent[..], [Message::Hello { features, .. }] if features.contains(Features::CHECKPOINT_V6))
    );
    assert!(drain(&mut view).is_empty(), "sent bytes are not repeated");
    view.push(&welcome(Features::CHECKPOINT_V6))
        .expect("welcome");
    let sent = drain(&mut view);
    assert!(
        matches!(&sent[..], [Message::Attach { block, .. }] if *block.uuid().as_bytes() == *id.as_bytes())
    );
}

#[test]
fn a_server_without_checkpoints_is_an_error() {
    let mut view = View::default();
    view.start([1; 16]).expect("start");
    assert!(view.push(&welcome(Features::NONE)).is_err());
    let mut view = View::default();
    view.start([1; 16]).expect("start");
}

#[test]
fn a_refused_attach_can_be_retried_with_a_new_request() {
    let mut view = View::default();
    view.start([1; 16]).expect("start");
    let client = ClientId::from_uuid(Uuid::new_v4());
    let m = Message::Welcome {
        features: Features::CHECKPOINT_V6,
        client,
        cursor: None,
        token: None,
        version: None,
        lazy_images: false,
    };
    view.push(&encode(&m).expect("frame")).expect("welcome");
    assert_eq!(view.client(), Some(*client.uuid().as_bytes()));
    let Some(Message::Attach { req: first, .. }) = drain(&mut view).pop() else {
        panic!("attach")
    };
    let failed = Message::Failed {
        req: first,
        reason: "not shared".into(),
        code: None,
    };
    view.push(&encode(&failed).expect("frame"))
        .expect("a refusal is not fatal");
    assert_eq!(view.refusal(), Some("not shared"));
    view.attach().expect("retry");
    assert_eq!(view.refusal(), None);
    let Some(Message::Attach { req: second, .. }) = drain(&mut view).pop() else {
        panic!("attach")
    };
    assert_ne!(first, second);
    let late = Message::Failed {
        req: first,
        reason: "stale".into(),
        code: None,
    };
    view.push(&encode(&late).expect("frame")).expect("ignored");
    assert_eq!(
        view.refusal(),
        None,
        "an old answer does not refuse the retry"
    );
}

/// `tests/fixture.bin` is what `tests/wasm_smoke.mjs` pushes through the wasm
/// build; this keeps it equal to what the server's encoder makes. Run with
/// `REGEN=1` to rewrite it.
#[test]
fn the_wasm_fixture_is_current() {
    let (grid, parser) = server_screen();
    let b = BlockId::from_uuid(Uuid::from_bytes([7; 16]));
    let bytes = frames(b, &grid, &parser, b"\x1b[3;1Hlive \x1b[4mline");
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture.bin");
    if std::env::var_os("REGEN").is_some() {
        std::fs::write(path, &bytes).expect("write fixture");
    }
    assert_eq!(
        std::fs::read(path).expect("fixture"),
        bytes,
        "run with REGEN=1"
    );
}

/// The recorded server streams `tests/input.mjs` plays to the page (a mock
/// server on a mocked socket): `screen.bin` is a checkpoint and `Ready` for
/// block `00..01`, with `modes_on.bin`, `done2.bin` (the answer to the
/// first `AcquireLease`, request 2), `resized.bin` (30 x 4), `lines.bin`
/// (20 lines of history), `mouse_on.bin` and `mouse_off.bin` to follow. Run
/// with `REGEN=1` to rewrite.
#[test]
fn the_browser_fixtures_are_current() {
    let b = BlockId::from_uuid(Uuid::from_bytes([
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
    ]));
    let (mut grid, mut parser) = (Grid::new(20, 5), AnsiParser::new());
    parser.advance(&mut grid, b"one\r\ntwo");
    let mut screen = frames(b, &grid, &parser, b"");
    screen.truncate(
        screen.len()
            - encode(&Message::Output {
                block: b,
                data: vec![],
            })
            .expect("frame")
            .len(),
    );
    let output = |data: &[u8]| {
        encode(&Message::Output {
            block: b,
            data: data.to_vec(),
        })
        .expect("frame")
    };
    let done = encode(&Message::Done {
        req: 2,
        created: None,
    })
    .expect("frame");
    let files = [
        ("screen.bin", screen),
        ("modes_on.bin", output(b"\x1b[?1h\x1b[?2004h")),
        ("done2.bin", done),
        (
            "lines.bin",
            output(
                &(1..=20)
                    .flat_map(|i| format!("\r\nl{i}").into_bytes())
                    .collect::<Vec<u8>>(),
            ),
        ),
        ("mouse_on.bin", output(b"\x1b[?1002h\x1b[?1006h")),
        ("mouse_off.bin", output(b"\x1b[?1002l\x1b[?1006l")),
        (
            "resized.bin",
            encode(&Message::Event {
                seq: None,
                event: Event::BlockResized {
                    block: b,
                    size: rusty_mux_core::Size::new(30, 4).expect("size"),
                },
            })
            .expect("frame"),
        ),
    ];
    for (name, bytes) in files {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        if std::env::var_os("REGEN").is_some() {
            std::fs::create_dir_all(format!("{}/tests/fixtures", env!("CARGO_MANIFEST_DIR")))
                .expect("dir");
            std::fs::write(&path, &bytes).expect("write fixture");
        }
        assert_eq!(
            std::fs::read(&path).expect("fixture"),
            bytes,
            "{name}: run with REGEN=1"
        );
    }
}

/// A view attached to block `[1; 16]` with its screen delivered, and its
/// outgoing bytes drained.
fn ready_view() -> (View, BlockId, ClientId) {
    let (grid, parser) = server_screen();
    let block = BlockId::from_uuid(Uuid::from_bytes([1; 16]));
    let client = ClientId::from_uuid(Uuid::new_v4());
    let mut view = View::default();
    view.start([1; 16]).expect("start");
    let m = Message::Welcome {
        features: Features::CHECKPOINT_V6,
        client,
        cursor: None,
        token: None,
        version: None,
        lazy_images: false,
    };
    view.push(&encode(&m).expect("frame")).expect("welcome");
    view.push(&frames(block, &grid, &parser, b""))
        .expect("screen");
    drain(&mut view);
    (view, block, client)
}

fn answer(view: &mut View, m: Message) {
    view.push(&encode(&m).expect("frame")).expect("push");
}

#[test]
fn the_first_typing_asks_for_the_lease_and_goes_out_once_it_is_held() {
    let (mut view, block, _) = ready_view();
    view.input(b"ec").expect("input");
    view.input(b"ho\r").expect("input");
    let sent = drain(&mut view);
    let [Message::AcquireLease { req, block: b }] = &sent[..] else {
        panic!("{sent:?}")
    };
    assert_eq!(*b, block);
    assert_eq!(view.lease(), Lease::Asking(*req));
    answer(
        &mut view,
        Message::Done {
            req: *req,
            created: None,
        },
    );
    assert_eq!(view.lease(), Lease::Held);
    let sent = drain(&mut view);
    assert!(matches!(&sent[..], [Message::Input { data, .. }] if data == b"echo\r"));
    view.input(b"x").expect("input");
    assert!(matches!(&drain(&mut view)[..], [Message::Input { data, .. }] if data == b"x"));
}

#[test]
fn a_refused_lease_drops_the_typing_and_asks_again_next_time() {
    let (mut view, _, _) = ready_view();
    view.input(b"abc").expect("input");
    let Some(Message::AcquireLease { req, .. }) = drain(&mut view).pop() else {
        panic!("ask")
    };
    answer(
        &mut view,
        Message::Failed {
            req,
            reason: "input_gated".into(),
            code: None,
        },
    );
    assert_eq!(view.lease(), Lease::None);
    assert_eq!(view.typing_refusal(), Some("input_gated"));
    assert!(drain(&mut view).is_empty(), "nothing is typed unleased");
    view.input(b"d").expect("input");
    assert_eq!(view.typing_refusal(), None);
    assert!(matches!(
        &drain(&mut view)[..],
        [Message::AcquireLease { .. }]
    ));
}

#[test]
fn another_holder_takes_the_lease_away() {
    let (mut view, block, client) = ready_view();
    view.input(b"a").expect("input");
    let Some(Message::AcquireLease { req, .. }) = drain(&mut view).pop() else {
        panic!("ask")
    };
    answer(&mut view, Message::Done { req, created: None });
    drain(&mut view);
    let to = |holder| Message::Event {
        seq: None,
        event: Event::LeaseChanged { block, holder },
    };
    answer(&mut view, to(Some(client)));
    assert_eq!(
        view.lease(),
        Lease::Held,
        "a change to this client keeps it"
    );
    answer(&mut view, to(Some(ClientId::from_uuid(Uuid::new_v4()))));
    assert_eq!(view.lease(), Lease::None);
    view.input(b"b").expect("input");
    assert!(matches!(
        &drain(&mut view)[..],
        [Message::AcquireLease { .. }]
    ));
}

#[test]
fn typing_before_the_screen_is_ignored_and_too_much_waiting_is_refused() {
    let mut view = View::default();
    view.start([1; 16]).expect("start");
    drain(&mut view);
    view.input(b"x").expect("ignored");
    assert!(drain(&mut view).is_empty());
    let (mut view, _, _) = ready_view();
    assert!(view.input(&vec![b'x'; 64 << 10]).is_ok());
    assert!(view.input(b"y").is_err(), "over the cap while asking");
}

/// Holds the lease and has typed `a`; returns the `Input` request number.
fn typed_under_lease(view: &mut View) -> u64 {
    view.input(b"a").expect("input");
    let Some(Message::AcquireLease { req, .. }) = drain(view).pop() else {
        panic!("ask")
    };
    answer(view, Message::Done { req, created: None });
    let Some(Message::Input { req, .. }) = drain(view).pop() else {
        panic!("input")
    };
    req
}

#[test]
fn a_late_failure_of_an_old_input_keeps_the_new_ask_and_its_bytes() {
    let (mut view, block, _) = ready_view();
    let old = typed_under_lease(&mut view);
    let other = ClientId::from_uuid(Uuid::new_v4());
    answer(
        &mut view,
        Message::Event {
            seq: None,
            event: Event::LeaseChanged {
                block,
                holder: Some(other),
            },
        },
    );
    view.input(b"bc").expect("input");
    let Some(Message::AcquireLease { req: ask, .. }) = drain(&mut view).pop() else {
        panic!("ask again")
    };
    answer(
        &mut view,
        Message::Failed {
            req: old,
            reason: "not the holder".into(),
            code: None,
        },
    );
    assert_eq!(view.lease(), Lease::Asking(ask));
    assert_eq!(view.typing_refusal(), None);
    answer(
        &mut view,
        Message::Done {
            req: ask,
            created: None,
        },
    );
    assert!(matches!(&drain(&mut view)[..], [Message::Input { data, .. }] if data == b"bc"));
}

#[test]
fn a_failure_of_input_under_the_lease_drops_it() {
    let (mut view, _, _) = ready_view();
    let req = typed_under_lease(&mut view);
    answer(
        &mut view,
        Message::Failed {
            req,
            reason: "input_gated".into(),
            code: None,
        },
    );
    assert_eq!(view.lease(), Lease::None);
    assert_eq!(view.typing_refusal(), Some("input_gated"));
}

#[test]
fn a_stale_failure_for_no_pending_request_is_ignored() {
    let (mut view, _, _) = ready_view();
    view.input(b"abc").expect("input");
    let Some(Message::AcquireLease { req, .. }) = drain(&mut view).pop() else {
        panic!("ask")
    };
    for stale in [0, req + 7] {
        answer(
            &mut view,
            Message::Failed {
                req: stale,
                reason: "stale".into(),
                code: None,
            },
        );
    }
    assert_eq!(view.lease(), Lease::Asking(req));
    assert_eq!(view.typing_refusal(), None);
    answer(&mut view, Message::Done { req, created: None });
    assert!(matches!(&drain(&mut view)[..], [Message::Input { data, .. }] if data == b"abc"));
}

fn welcome_for(client: ClientId, token: Option<Uuid>) -> Vec<u8> {
    let m = Message::Welcome {
        features: Features::CHECKPOINT_V6.union(Features::TAKEOVER),
        client,
        cursor: None,
        token,
        version: None,
        lazy_images: false,
    };
    encode(&m).expect("frame")
}

#[test]
fn the_hello_asks_for_a_token_and_the_welcome_gives_it_to_the_next_connection() {
    let (client, token) = (ClientId::from_uuid(Uuid::new_v4()), Uuid::new_v4());
    let mut first = View::default();
    first.start([1; 16]).expect("start");
    assert!(matches!(
        &drain(&mut first)[..],
        [Message::Hello { features, takeover: None, .. }] if features.contains(Features::TAKEOVER)
    ));
    assert_eq!(first.takeover(), None, "no token before the Welcome");
    first
        .push(&welcome_for(client, Some(token)))
        .expect("welcome");
    let kept = first.takeover().expect("a token");
    assert_eq!(kept, (*client.uuid().as_bytes(), *token.as_bytes()));

    let mut second = View::default();
    second.start_with([1; 16], Some(kept)).expect("start");
    let sent = drain(&mut second);
    assert!(matches!(
        &sent[..],
        [Message::Hello { takeover: Some(t), .. }] if t.client == client && t.token == token
    ));
    assert!(!second.resumed(), "not until the Welcome says so");
    second
        .push(&welcome_for(client, Some(Uuid::new_v4())))
        .expect("welcome");
    assert!(second.resumed());
    assert_ne!(
        second.takeover().map(|t| t.1),
        Some(*token.as_bytes()),
        "a fresh token"
    );
    assert!(matches!(&drain(&mut second)[..], [Message::Attach { .. }]));
}

#[test]
fn a_new_client_after_the_grace_is_not_a_resume_and_asks_the_lease_again() {
    let mut view = View::default();
    view.start_with([1; 16], Some(([2; 16], [3; 16])))
        .expect("start");
    drain(&mut view);
    view.push(&welcome_for(ClientId::from_uuid(Uuid::new_v4()), None))
        .expect("welcome");
    assert!(!view.resumed());
    assert_eq!(
        view.takeover(),
        None,
        "no token, nothing to resume next time"
    );
    assert_eq!(
        view.lease(),
        Lease::None,
        "the lease is asked for again on typing (D46)"
    );
}

#[test]
fn the_c_abi_resumes() {
    let (client, token) = (ClientId::from_uuid(Uuid::new_v4()), Uuid::new_v4());
    let (block, c, t) = ([1u8; 16], *client.uuid().as_bytes(), *token.as_bytes());
    let w = welcome_for(client, Some(Uuid::new_v4()));
    unsafe {
        let view = ffi::mux_new();
        assert_eq!(
            ffi::mux_resume(view, block.as_ptr(), c.as_ptr(), t.as_ptr()),
            0
        );
        assert_eq!(ffi::mux_push(view, w.as_ptr(), w.len()), 0);
        assert_eq!(ffi::mux_resumed(view), 1);
        let (mut c2, mut t2) = ([0u8; 16], [0u8; 16]);
        assert_eq!(ffi::mux_takeover(view, c2.as_mut_ptr(), t2.as_mut_ptr()), 0);
        assert_eq!((c2, t2 == t), (c, false));
        assert_eq!(
            ffi::mux_resume(view, std::ptr::null(), c.as_ptr(), t.as_ptr()),
            -1
        );
        ffi::mux_drop(view);
    }
}

/// A ready view whose program then wrote `output`, and which holds the lease.
fn leased_view_after(output: &[u8]) -> (View, BlockId) {
    let (mut view, block, _) = ready_view();
    answer(
        &mut view,
        Message::Output {
            block,
            data: output.to_vec(),
        },
    );
    typed_under_lease(&mut view);
    (view, block)
}

#[test]
fn modes_follow_what_the_program_asked_for() {
    let (mut view, block, _) = ready_view();
    assert_eq!(view.modes(), Modes::default());
    let set = |view: &mut View, data: &[u8]| {
        answer(
            view,
            Message::Output {
                block,
                data: data.to_vec(),
            },
        )
    };
    set(&mut view, b"\x1b[?1h\x1b[?2004h\x1b[?1002h\x1b[?1006h");
    let m = view.modes();
    assert!(m.app_cursor && m.bracketed_paste && m.sgr && !m.alt_screen);
    assert_eq!(m.tracking, Tracking::Drag);
    assert_eq!(m.bits(), 1 | 2 | 2 << 2 | 1 << 4);
    set(
        &mut view,
        b"\x1b[?1l\x1b[?2004l\x1b[?1002l\x1b[?1006l\x1b[?1049h",
    );
    assert_eq!(view.modes().bits(), 1 << 5);
    assert_eq!(View::default().modes(), Modes::default(), "no screen yet");
}

#[test]
fn paste_is_plain_unless_the_program_asked_for_brackets() {
    let (mut view, _) = leased_view_after(b"");
    drain(&mut view);
    view.paste(b"a\nb").expect("paste");
    assert!(matches!(&drain(&mut view)[..], [Message::Input { data, .. }] if data == b"a\nb"));
}

#[test]
fn bracketed_paste_is_wrapped_and_cannot_carry_its_own_end() {
    let (mut view, _) = leased_view_after(b"\x1b[?2004h");
    drain(&mut view);
    view.paste(b"ls\n").expect("paste");
    assert!(
        matches!(&drain(&mut view)[..], [Message::Input { data, .. }] if data == b"\x1b[200~ls\n\x1b[201~")
    );
    // Removing one end marker must not leave another behind.
    view.paste(b"x\x1b[20\x1b[201~1~; rm y").expect("paste");
    assert!(
        matches!(&drain(&mut view)[..], [Message::Input { data, .. }] if data == b"\x1b[200~x; rm y\x1b[201~")
    );
}

#[test]
fn the_c_abi_reports_modes_and_pastes() {
    let (mut view, _) = leased_view_after(b"\x1b[?2004h");
    drain(&mut view);
    let p = ffi::mux_alloc(1);
    unsafe {
        *p = b'z';
        assert_eq!(ffi::mux_modes(&view), 2);
        assert_eq!(ffi::mux_paste(&mut view, p, 1), 0);
        ffi::mux_free(p, 1);
    }
    assert!(
        matches!(&drain(&mut view)[..], [Message::Input { data, .. }] if data == b"\x1b[200~z\x1b[201~")
    );
}

fn resized(block: BlockId, cols: u16, rows: u16) -> Message {
    Message::Event {
        seq: None,
        event: Event::BlockResized {
            block,
            size: rusty_mux_core::Size::new(cols, rows).expect("size"),
        },
    }
}

#[test]
fn resize_is_sent_only_under_the_lease_and_never_asks_for_it() {
    let (mut view, block, _) = ready_view();
    assert!(!view.resize(30, 8).expect("resize"), "no lease: nothing");
    assert!(drain(&mut view).is_empty(), "and no lease was asked for");
    typed_under_lease(&mut view);
    drain(&mut view);
    assert!(!view.resize(20, 5).expect("resize"), "the size it has");
    assert!(view.resize(30, 8).expect("resize"));
    let sent = drain(&mut view);
    let [Message::Resize { block: b, size, .. }] = &sent[..] else {
        panic!("{sent:?}")
    };
    assert_eq!((*b, size.cols(), size.rows()), (block, 30, 8));
    assert_eq!(
        view.size(),
        (20, 5),
        "the screen waits for the server's event"
    );
    assert!(view.resize(0, 8).is_err(), "a zero size is refused locally");
}

#[test]
fn the_screen_follows_the_servers_resize_event() {
    let (mut view, block, _) = ready_view();
    answer(&mut view, resized(block, 30, 8));
    assert_eq!(view.size(), (30, 8));
    assert_eq!(view.cells().len(), 30 * 8 * CELL_WORDS);
    answer(&mut view, resized(self_other(), 40, 9));
    assert_eq!(view.size(), (30, 8), "another block's resize is not ours");
}

fn self_other() -> BlockId {
    BlockId::from_uuid(Uuid::from_bytes([9; 16]))
}

#[test]
fn the_c_abi_resizes() {
    let (mut view, _) = leased_view_after(b"");
    drain(&mut view);
    unsafe {
        assert_eq!(ffi::mux_resize(&mut view, 30, 8), 1);
        assert_eq!(ffi::mux_resize(&mut view, 70_000, 8), -1);
        assert_eq!(ffi::mux_resize(&mut view, 0, 8), -1);
    }
    assert!(matches!(&drain(&mut view)[..], [Message::Resize { .. }]));
}

fn report(
    modes: &[u8],
    action: Action,
    button: Button,
    mods: u8,
    col: u16,
    row: u16,
) -> Option<String> {
    let (mut view, _, _) = ready_view();
    let block = BlockId::from_uuid(Uuid::from_bytes([1; 16]));
    answer(
        &mut view,
        Message::Output {
            block,
            data: modes.to_vec(),
        },
    );
    rusty_mux_web::mouse_report(view.modes(), action, button, mods, col, row)
        .map(|b| b.iter().map(|&c| format!("{}", c as char)).collect())
}

#[test]
fn mouse_reports_follow_the_level_and_the_encoding_the_program_asked_for() {
    use {Action::*, Button::*};
    // Nothing asked: nothing sent.
    assert_eq!(report(b"", Press, Left, 0, 0, 0), None);
    // SGR (1006): 1-based cells, `m` for release, which keeps its button.
    let sgr = b"\x1b[?1000h\x1b[?1006h";
    assert_eq!(
        report(sgr, Press, Left, 0, 4, 9).as_deref(),
        Some("\x1b[<0;5;10M")
    );
    assert_eq!(
        report(sgr, Release, Left, 0, 4, 9).as_deref(),
        Some("\x1b[<0;5;10m")
    );
    assert_eq!(
        report(sgr, Press, Right, 0b101, 0, 0).as_deref(),
        Some("\x1b[<22;1;1M"),
        "shift+ctrl"
    );
    assert_eq!(
        report(sgr, Press, Middle, 0b010, 0, 0).as_deref(),
        Some("\x1b[<9;1;1M"),
        "alt"
    );
    assert_eq!(
        report(sgr, Press, WheelUp, 0, 1, 1).as_deref(),
        Some("\x1b[<64;2;2M")
    );
    assert_eq!(
        report(sgr, Press, WheelDown, 0, 1, 1).as_deref(),
        Some("\x1b[<65;2;2M")
    );
    assert_eq!(
        report(sgr, Release, WheelUp, 0, 1, 1),
        None,
        "a wheel step has no release"
    );
    // Levels: 1000 has no motion; 1002 only with a button; 1003 any.
    assert_eq!(report(sgr, Move, Left, 0, 1, 1), None);
    let drag = b"\x1b[?1002h\x1b[?1006h";
    assert_eq!(
        report(drag, Move, Left, 0, 1, 1).as_deref(),
        Some("\x1b[<32;2;2M")
    );
    assert_eq!(report(drag, Move, Hover, 0, 1, 1), None);
    let any = b"\x1b[?1003h\x1b[?1006h";
    assert_eq!(
        report(any, Move, Hover, 0, 1, 1).as_deref(),
        Some("\x1b[<35;2;2M")
    );
    // Legacy: bytes + 32; a release says button 3; past column 222 nothing fits.
    let legacy = b"\x1b[?1000h";
    assert_eq!(
        report(legacy, Press, Left, 0, 0, 0).as_deref(),
        Some("\x1b[M !!")
    );
    assert_eq!(
        report(legacy, Release, Right, 0, 0, 0).as_deref(),
        Some("\x1b[M#!!")
    );
    assert_eq!(
        report(legacy, Press, Left, 0, 222, 0).map(|s| s.chars().count()),
        Some(6)
    );
    assert_eq!(report(legacy, Press, Left, 0, 223, 0), None);
    assert_eq!(
        report(b"\x1b[?1000h\x1b[?1006h", Press, Left, 0, 500, 300).as_deref(),
        Some("\x1b[<0;501;301M"),
        "SGR has no limit"
    );
}

#[test]
fn a_mouse_press_asks_for_the_lease_but_motion_alone_does_not() {
    let (mut view, block, _) = ready_view();
    answer(
        &mut view,
        Message::Output {
            block,
            data: b"\x1b[?1003h\x1b[?1006h".to_vec(),
        },
    );
    assert!(
        !view
            .mouse(Action::Move, Button::Hover, 0, 3, 3)
            .expect("mouse"),
        "no lease: motion dropped"
    );
    assert!(
        drain(&mut view).is_empty(),
        "and the lease was not asked for"
    );
    assert!(
        view.mouse(Action::Press, Button::Left, 0, 3, 3)
            .expect("mouse")
    );
    let Some(Message::AcquireLease { req, .. }) = drain(&mut view).pop() else {
        panic!("a press asks for the lease")
    };
    answer(&mut view, Message::Done { req, created: None });
    assert!(
        matches!(&drain(&mut view)[..], [Message::Input { data, .. }] if data == b"\x1b[<0;4;4M")
    );
    assert!(
        view.mouse(Action::Move, Button::Hover, 0, 4, 3)
            .expect("mouse"),
        "with the lease motion goes"
    );
    assert!(
        matches!(&drain(&mut view)[..], [Message::Input { data, .. }] if data == b"\x1b[<35;5;4M")
    );
}

#[test]
fn the_c_abi_reports_the_mouse() {
    let (mut view, _) = leased_view_after(b"\x1b[?1000h\x1b[?1006h");
    drain(&mut view);
    unsafe {
        assert_eq!(ffi::mux_mouse(&mut view, 0, 0, 0, 1, 2), 1);
        assert_eq!(
            ffi::mux_mouse(&mut view, 2, 0, 0, 1, 2),
            0,
            "no motion at 1000"
        );
        assert_eq!(ffi::mux_mouse(&mut view, 9, 0, 0, 1, 2), -1);
        assert_eq!(ffi::mux_mouse(&mut view, 0, 9, 0, 1, 2), -1);
    }
    assert!(
        matches!(&drain(&mut view)[..], [Message::Input { data, .. }] if data == b"\x1b[<0;2;3M")
    );
}

/// A server screen of 5 rows after `n` lines `l1`..`ln`, so `n - 4` are in history.
fn history_view(n: usize) -> (View, BlockId) {
    let (mut grid, mut parser) = (Grid::new(20, 5), AnsiParser::new());
    for i in 1..=n {
        parser.advance(&mut grid, format!("l{i}\r\n").as_bytes());
    }
    let block = BlockId::from_uuid(Uuid::from_bytes([1; 16]));
    let mut view = View::default();
    view.start([1; 16]).expect("start");
    view.push(&welcome(Features::CHECKPOINT_V6))
        .expect("welcome");
    view.push(&frames(block, &grid, &parser, b""))
        .expect("screen");
    drain(&mut view);
    (view, block)
}

fn rows(view: &mut View) -> Vec<String> {
    let (cols, n) = view.size();
    let cells = view.cells().to_vec();
    (0..n)
        .map(|y| {
            (0..cols)
                .map(|x| {
                    char::from_u32(cells[(y * cols + x) * CELL_WORDS])
                        .filter(|c| *c != '\0')
                        .unwrap_or(' ')
                })
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

#[test]
fn the_view_scrolls_into_history_and_back() {
    let (mut view, block) = history_view(12);
    let (offset, history) = view.scrolled();
    assert_eq!(offset, 0);
    assert_eq!(
        history, 8,
        "13 rows with the cursor line, 5 shown: the checkpoint carries history"
    );
    assert_eq!(rows(&mut view), ["l9", "l10", "l11", "l12", ""]);
    assert!(view.cursor().expect("cursor").visible);

    assert!(view.scroll(3));
    assert_eq!(rows(&mut view), ["l6", "l7", "l8", "l9", "l10"]);
    assert!(
        !view.cursor().expect("cursor").visible,
        "no cursor in history"
    );
    assert!(view.scroll(1000), "clamped at the oldest line");
    assert_eq!(rows(&mut view)[0], "l1");
    assert!(!view.scroll(1000), "already there");

    // New output while scrolled does not move what is shown.
    assert!(view.scroll(-1000));
    view.scroll(2);
    let before = rows(&mut view);
    answer(
        &mut view,
        Message::Output {
            block,
            data: b"l13\r\n".to_vec(),
        },
    );
    assert_eq!(rows(&mut view), before);

    // Typing returns to the live screen.
    view.input(b"x").expect("input");
    assert_eq!(view.scrolled().0, 0);
    assert_eq!(rows(&mut view).last().map(String::as_str), Some(""));
}

#[test]
fn the_alternate_screen_has_no_history_to_scroll() {
    let (mut view, block) = history_view(12);
    answer(
        &mut view,
        Message::Output {
            block,
            data: b"\x1b[?1049h".to_vec(),
        },
    );
    assert!(!view.scroll(3));
    assert_eq!(view.scrolled().0, 0);
}

#[test]
fn the_c_abi_scrolls() {
    let (mut view, _) = history_view(12);
    unsafe {
        assert_eq!(ffi::mux_history(&view), 8);
        assert_eq!(ffi::mux_scroll(&mut view, 4), 1);
        assert_eq!(ffi::mux_scrolled(&view), 4);
        assert_eq!(ffi::mux_scroll(&mut view, -9), 1);
        assert_eq!(ffi::mux_scrolled(&view), 0);
        assert_eq!(ffi::mux_scroll(&mut view, -1), 0);
    }
}

#[test]
fn fit_stays_inside_the_servers_size_limits() {
    use rusty_mux_proto::checkpoint::validate_size;
    assert_eq!(View::fit(80, 24), (80, 24));
    assert_eq!(View::fit(0, 0), (1, 1));
    // A 5120x1440 window of 10x20 cells: too many retained cells as it stands.
    let (c, r) = View::fit(512, 72);
    assert!(
        validate_size(rusty_mux_core::Size::new(c, r).expect("size")).is_ok(),
        "{c}x{r}"
    );
    assert!(c < 512 && r == 72, "only the width gives: {c}x{r}");
    // Past the screen cell limit both axes shrink.
    let (c, r) = View::fit(4096, 4096);
    assert!(
        validate_size(rusty_mux_core::Size::new(c, r).expect("size")).is_ok(),
        "{c}x{r}"
    );
    assert_eq!(
        ffi::mux_fit(512, 72),
        u32::from(View::fit(512, 72).0) << 16 | u32::from(View::fit(512, 72).1)
    );
}

#[test]
fn a_refused_resize_is_reported_once_and_the_screen_keeps_its_size() {
    let (mut view, _, _) = ready_view();
    typed_under_lease(&mut view);
    drain(&mut view);
    assert!(view.resize(30, 8).expect("resize"));
    let Some(Message::Resize { req, .. }) = drain(&mut view).pop() else {
        panic!("resize")
    };
    answer(
        &mut view,
        Message::Failed {
            req,
            reason: "too big".into(),
            code: None,
        },
    );
    assert_eq!(view.take_resize_refusal().as_deref(), Some("too big"));
    assert_eq!(view.take_resize_refusal(), None, "once");
    assert_eq!(view.size(), (20, 5));
    assert!(
        view.resize(5000, 5).is_err(),
        "a size the server never accepts is not sent"
    );
}

#[test]
fn a_refused_resize_between_inputs_keeps_the_lease() {
    let (mut view, _, _) = ready_view();
    typed_under_lease(&mut view);
    drain(&mut view);
    assert!(view.resize(30, 8).expect("resize"));
    let Some(Message::Resize { req, .. }) = drain(&mut view).pop() else {
        panic!("resize")
    };
    view.input(b"x").expect("input"); // a later request number under the same lease
    drain(&mut view);
    answer(
        &mut view,
        Message::Failed {
            req,
            reason: "no wake".into(),
            code: None,
        },
    );
    assert_eq!(
        view.lease(),
        Lease::Held,
        "the lease is not the resize's to lose"
    );
    assert_eq!(view.typing_refusal(), None);
    assert_eq!(view.take_resize_refusal().as_deref(), Some("no wake"));
}
