use super::*;

use rusty_sha2::{Hash, Sha256};

fn payload(n: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 7 + 3) % 251) as u8).collect()
}

fn digest(dark: &[bool]) -> String {
    let mut sha = Sha256::new();
    sha.update(&dark.iter().map(|&d| u8::from(d)).collect::<Vec<_>>());
    rusty_hex::encode(&sha.finalize())
}

/// (payload bytes, version, mask, SHA-256 of the 0/1 modules) from a
/// reference encoder (python `qrcode` 8.x) forced to the same version and mask.
const REFERENCE: [(usize, usize, u32, &str); 10] = [
    (
        10,
        1,
        0,
        "40385e37f3b7813396bccf256a36d8f8e0d2504289584c196782443da99125ac",
    ),
    (
        17,
        1,
        3,
        "896c76ff2e6d572474c0b9138d32917b317705a6babd5c49191c46d4b8b84d77",
    ),
    (
        30,
        2,
        5,
        "b50185549fcc10f9057155dd9ebde48f9c3abbb73e12db1a66ead57188ff0c31",
    ),
    (
        50,
        3,
        1,
        "13a3dc489b958152c97e0fdd26208605e3545c8d7d47fd55cab5e4626adab601",
    ),
    (
        100,
        5,
        7,
        "a409cd89a709bbfcd3fc27fd09a9a7771bdd38bc023617551188373775406efe",
    ),
    (
        130,
        6,
        2,
        "d627deeef77f7a1af6f55f5319ea472147644c31b984cd22ed9fc548bde20ca4",
    ),
    (
        150,
        7,
        4,
        "58db86b9711719d0fc6f7e619a0368d15534bcddfafb04297676897562e794ba",
    ),
    (
        210,
        9,
        6,
        "7ae19a5ac33ca27d50c5add66a78c125abbdd1aac03976f15302d665ef4d2b68",
    ),
    (
        260,
        10,
        0,
        "3d82a7b1e43db0f55c3abed31cfb2ef518359e6e49d8f1d88b8ed9778dae82c2",
    ),
    (
        271,
        10,
        3,
        "5d80f277b2efe5c5c662b1412ef28ffe17b7f60f36abcb7532acd861c61973f7",
    ),
];

#[test]
fn modules_match_the_reference_encoder_at_every_version_and_mask() {
    for (n, version, mask, want) in REFERENCE {
        let grid = Grid::new(version).with_data(&interleave(version, &data(version, &payload(n))));
        assert_eq!(
            digest(&grid.masked(mask).dark),
            want,
            "{n} bytes, v{version}, mask {mask}"
        );
    }
}

#[test]
fn the_smallest_version_that_fits_is_chosen() {
    for (n, version) in [
        (0, 1),
        (17, 1),
        (18, 2),
        (32, 2),
        (33, 3),
        (106, 5),
        (107, 6),
        (271, 10),
    ] {
        let qr = encode(&payload(n)).expect("fits");
        assert_eq!(qr.size(), version * 4 + 17, "{n} bytes");
    }
}

#[test]
fn a_payload_past_the_largest_version_is_refused() {
    assert_eq!(encode(&payload(272)), Err(TooLong(272)));
    assert!(TooLong(272).to_string().contains("271"));
}

#[test]
fn capacities_are_the_standard_byte_mode_figures_for_level_l() {
    let want = [17, 32, 53, 78, 106, 134, 154, 192, 230, 271];
    for (v, cap) in want.into_iter().enumerate() {
        assert_eq!(capacity(v + 1), cap, "version {}", v + 1);
    }
}

#[test]
fn half_blocks_draw_a_quiet_zone_and_two_rows_a_line() {
    let qr = encode(b"rustymux://pair").expect("fits");
    let text = qr.half_blocks();
    let width = qr.size() + 8;
    assert!(text.lines().all(|l| l.chars().count() == width));
    assert_eq!(text.lines().count(), (qr.size() + 8).div_ceil(2));
    // The first lines are the quiet zone: all light.
    assert!(
        text.lines()
            .next()
            .is_some_and(|l| l.chars().all(|c| c == '\u{2588}'))
    );
    assert!(!qr.dark(-1, 0) && !qr.dark(0, qr.size() as i32));
    assert!(qr.dark(0, 0), "the finder's corner is dark");
}
