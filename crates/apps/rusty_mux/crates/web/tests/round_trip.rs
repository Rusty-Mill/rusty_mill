//! Native round trip: the bytes a server sends decode to the same screen the
//! server holds (the wasm module runs this same code).
use rusty_mux_core::BlockId;
use rusty_mux_proto::{Message, encode};
use rusty_mux_web::{CELL_WORDS, View, ffi};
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
