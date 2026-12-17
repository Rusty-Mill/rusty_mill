use rusty_render_consumer::{FIXTURES, SIZE, render};

/// Pixels of the gallery at the pinned tag. A tag bump that changes rendering fails here:
/// look at the PPM (`cargo run -- out.ppm`), then update the value in the bump PR.
const GOLDEN: (usize, usize, u64) = (480, 280, 9337224152529951022);

#[test]
fn renders_every_fixture() {
    let (frame, pixmap) = render().expect("render");
    assert_eq!((pixmap.width, pixmap.height), SIZE);
    let texts = frame
        .scene
        .items
        .iter()
        .filter(|i| matches!(i, rusty_render::Item::Text(_)))
        .count();
    assert_eq!(
        texts,
        1 + 2 * FIXTURES.len(),
        "title plus name and note per fixture"
    );
}

#[test]
fn is_deterministic_and_matches_golden() {
    let a = render().expect("render").1.fingerprint();
    assert_eq!(a, render().expect("render").1.fingerprint());
    assert_eq!(a, GOLDEN);
}
