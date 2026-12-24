//! Crafted CRC-valid files exercise the parser's rejection checks through the
//! public `parse`: the array-length cap, the header CRC and invalid UTF-8.
#![allow(clippy::unwrap_used, clippy::panic)]

use rl_replay::{crc, parse, Error, Property};

/// Most entries an array property may hold; mirrors the private limit.
const MAX_ARRAY_LEN: usize = 25_000;

fn name(out: &mut Vec<u8>, value: &str) {
    out.extend_from_slice(&(value.len() as i32 + 1).to_le_bytes());
    out.extend_from_slice(value.as_bytes());
    out.push(0);
}

fn header_start() -> Vec<u8> {
    let mut out = Vec::new();
    for version in [868i32, 27, 10] {
        out.extend_from_slice(&version.to_le_bytes());
    }
    name(&mut out, "TAGame.Replay_Soccar_TA");
    out
}

fn file(header: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for section in [header, b"content"] {
        out.extend_from_slice(&(section.len() as u32).to_le_bytes());
        out.extend_from_slice(&crc(section).to_le_bytes());
        out.extend_from_slice(section);
    }
    out
}

/// A header with one array property of `rows` empty rows. Returns the header
/// and the offset of the array-length field within it.
fn array_header(rows: usize) -> (Vec<u8>, usize) {
    let mut h = header_start();
    name(&mut h, "rows");
    name(&mut h, "ArrayProperty");
    h.extend_from_slice(&0u64.to_le_bytes());
    let length_at = h.len();
    h.extend_from_slice(&(rows as i32).to_le_bytes());
    for _ in 0..rows {
        name(&mut h, "None");
    }
    name(&mut h, "None");
    (h, length_at)
}

#[test]
fn an_array_over_the_length_cap_is_a_bad_length() {
    let (h, length_at) = array_header(MAX_ARRAY_LEN + 1);
    assert_eq!(
        parse(&file(&h)).unwrap_err(),
        Error::BadLength {
            what: "array length",
            offset: 8 + length_at,
            value: MAX_ARRAY_LEN as i64 + 1,
        }
    );
}

#[test]
fn an_array_at_the_length_cap_is_accepted() {
    let (h, _) = array_header(MAX_ARRAY_LEN);
    let data = file(&h);
    let replay = parse(&data).unwrap();
    let Some(Property::Array(rows)) = replay.header.get("rows") else {
        panic!("rows missing");
    };
    assert_eq!(rows.len(), MAX_ARRAY_LEN);
}

#[test]
fn a_corrupt_header_is_a_header_crc_error() {
    let mut h = header_start();
    name(&mut h, "None");
    let mut data = file(&h);
    data[8] ^= 1; // first header byte; the stored CRC no longer matches
    let err = parse(&data).unwrap_err();
    let Error::Crc {
        section,
        stored,
        actual,
        ..
    } = err
    else {
        panic!("{err}");
    };
    assert_eq!(section, "header");
    assert_ne!(stored, actual);
}

#[test]
fn a_property_key_that_is_not_utf8_is_rejected_at_its_bytes() {
    let mut h = header_start();
    h.extend_from_slice(&3i32.to_le_bytes()); // key: two bytes and a NUL
    let bytes_at = h.len();
    h.extend_from_slice(&[0xFF, 0xFE, 0]);
    name(&mut h, "None");
    assert_eq!(
        parse(&file(&h)).unwrap_err(),
        Error::InvalidUtf8 {
            offset: 8 + bytes_at
        }
    );
}
