//! A gallery drawn only through `rusty_render`'s public API, from fixtures.

use rusty_render::{Chrome, Frame, Node, Pixmap, Rect, Theme, UiText, Weight, compose};

/// One row of the gallery: a name, a note and a state colour.
pub struct Fixture {
    pub name: &'static str,
    pub note: &'static str,
    pub ok: bool,
}

pub const FIXTURES: [Fixture; 4] = [
    Fixture {
        name: "Inbox",
        note: "3 decisions waiting",
        ok: false,
    },
    Fixture {
        name: "Board",
        note: "all lanes drained",
        ok: true,
    },
    Fixture {
        name: "Portfolio",
        note: "rebalance due",
        ok: false,
    },
    Fixture {
        name: "Notes",
        note: "synced a minute ago",
        ok: true,
    },
];

pub const SIZE: (usize, usize) = (480, 280);

fn row(f: &Fixture, c: &Chrome) -> Node {
    let mark = Node::row()
        .width(8.0)
        .height(8.0)
        .fill(if f.ok { c.success } else { c.failure }, 4.0);
    Node::row()
        .gap(12.0)
        .pad(12.0)
        .fill(c.raised, 8.0)
        .border(1.0, c.line)
        .child(mark)
        .child(Node::text(f.name, Weight::Medium, 15.0, c.text))
        .child(Node::text(f.note, Weight::Regular, 13.0, c.muted).grow(1.0))
}

/// The view: a titled column of fixture rows on the base surface.
pub fn view(c: &Chrome) -> Node {
    Node::column()
        .gap(8.0)
        .pad(16.0)
        .fill(c.base, 0.0)
        .child(Node::text("Gallery", Weight::Medium, 20.0, c.text))
        .children(FIXTURES.iter().map(|f| row(f, c)))
}

/// Lay the gallery out and paint it with the default theme.
pub fn render() -> Result<(Frame, Pixmap), &'static str> {
    let mut text = UiText::embedded().ok_or("embedded fonts did not parse")?;
    let chrome = Chrome::from_theme(&Theme::default());
    let (w, h) = SIZE;
    let frame = compose(
        &view(&chrome),
        Rect {
            x: 0.0,
            y: 0.0,
            w: w as f32,
            h: h as f32,
        },
        &text,
    );
    let mut pixmap = Pixmap::new(w, h, chrome.base);
    frame.scene.paint(&mut pixmap, &mut text);
    Ok((frame, pixmap))
}

/// Binary PPM (P6) of `pixmap`, so a person can look at the result.
pub fn ppm(pixmap: &Pixmap) -> Vec<u8> {
    let mut out = format!("P6\n{} {}\n255\n", pixmap.width, pixmap.height).into_bytes();
    out.extend(
        pixmap
            .pixels()
            .iter()
            .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]),
    );
    out
}
