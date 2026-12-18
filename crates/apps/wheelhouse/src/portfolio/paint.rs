//! Paints the tab's rows into a pixmap under the strip: one raised panel, a
//! title, then rows scrolled by whole rows. App tabs are drawn in pixels
//! (Nano, 2026-12-07); colours are the chrome's, none is new.

use super::rows::{Row, Tone};
use rusty_term::gui::{Node, Pixmap, Rect, Skin, UiText, Weight, compose};

/// The strip above the view and the view's inset from it and the sides.
pub(super) const STRIP_H: f32 = 52.0;
pub(super) const INSET: f32 = 8.0;
const MARGIN: f32 = Skin::MARGIN;
const RADIUS: f32 = 9.0;
const TITLE_PX: f32 = 16.0;
const NAME_PX: f32 = 13.0;
const SMALL_PX: f32 = 12.0;
const ROW_H: f32 = 48.0;
const HEAD_H: f32 = 40.0;

/// The view's size in px for a window `view` px wide and high at `s`.
pub(super) fn size(view: (f32, f32), s: f32) -> (usize, usize) {
    let w = (view.0 - 2.0 * INSET * s).max(1.0);
    let h = (view.1 - (STRIP_H + INSET) * s).max(1.0);
    (w.round() as usize, h.round() as usize)
}

/// How many rows fit a view of height `h` px at `s`.
pub(super) fn visible(h: usize, s: f32) -> usize {
    (((h as f32) - (HEAD_H + 2.0 * MARGIN) * s) / (ROW_H * s))
        .floor()
        .max(1.0) as usize
}

/// The tab as a tree for a view of `size` px: one raised panel, a title, then
/// `skip`-th row on, as many as fit. The picked row sits on a bar.
pub(super) fn view(
    rows: &[Row],
    skip: usize,
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    font: &UiText,
    (w, h): (usize, usize),
) -> Node {
    let (m, inner) = (MARGIN * s, w as f32 - 2.0 * MARGIN * s);
    let title = Node::text(
        "Portfolio Intelligence",
        Weight::Medium,
        TITLE_PX * s,
        c.text,
    )
    .height(HEAD_H * s);
    Node::column()
        .fill(c.base, RADIUS * s)
        .border(s, c.line)
        .child(gap(m))
        .child(padded(m, title))
        .children(
            rows.iter()
                .skip(skip)
                .take(visible(h, s))
                .map(|row| line(row, Skin::new(c, s), font, inner)),
        )
}

fn gap(h: f32) -> Node {
    Node::row().height(h)
}

/// `child` between the panel's side margins.
fn padded(m: f32, child: Node) -> Node {
    Node::row()
        .child(Node::row().width(m))
        .child(child.grow(1.0))
        .child(Node::row().width(m))
}

/// One row: a name over its detail, on a bar when picked. Each line is a
/// 28 px box centred on the line the pixel painter used (14 and 34 px down).
fn line(
    row: &Row,
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    font: &UiText,
    inner: f32,
) -> Node {
    let (name, rest) = match row.tone {
        Tone::Plain => (c.text, c.muted),
        Tone::Notice => (c.accent, c.muted),
        Tone::Dimmed => (c.dim, c.dim),
    };
    let (m, npx, spx) = (MARGIN * s, NAME_PX * s, SMALL_PX * s);
    let mut out = Node::stack().height(ROW_H * s);
    if row.picked {
        out = out.child(Node::row().fill(c.raised, 6.0 * s).inset(
            6.0 * s,
            -2.0 * s,
            6.0 * s,
            6.0 * s,
        ));
    }
    let title = font.fit(&row.title, Weight::Medium, npx, inner);
    out = out.child(Node::text(&title, Weight::Medium, npx, name).inset(
        m,
        0.0,
        m,
        (ROW_H - 28.0) * s,
    ));
    if row.detail.is_empty() {
        return out;
    }
    let detail = font.fit(&row.detail, Weight::Regular, spx, inner);
    out.child(Node::text(&detail, Weight::Regular, spx, rest).inset(m, 20.0 * s, m, 0.0))
}

/// The tab on a fresh pixmap with the CPU backend.
pub(super) fn paint(
    rows: &[Row],
    skip: usize,
    look: Skin,
    font: &mut UiText,
    view_px: (f32, f32),
) -> Pixmap {
    let (w, h) = size(view_px, look.scale);
    let tree = view(rows, skip, look, font, (w, h));
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        w: w as f32,
        h: h as f32,
    };
    let mut out = Pixmap::clear(w, h);
    compose(&tree, whole, font).scene.paint(&mut out, font);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_never_collapses_and_visible_is_at_least_one() {
        assert_eq!(size((0.0, 0.0), 1.0), (1, 1));
        assert_eq!(visible(1, 1.0), 1);
        assert!(visible(600, 1.0) > 5);
    }

    fn rows() -> Vec<Row> {
        let r = |t: &str, d: &str, tone, picked| Row {
            title: t.into(),
            detail: d.into(),
            tone,
            item: None,
            picked,
        };
        vec![
            r("First finding", "detail one", Tone::Plain, false),
            r("Second finding", "detail two", Tone::Notice, true),
            r("Third", "", Tone::Dimmed, false),
        ]
    }

    fn painted(skip: usize) -> Pixmap {
        let theme = rusty_term::core::Theme::default();
        let chrome = rusty_term::gui::Chrome::from_theme(&theme);
        let mut font = UiText::embedded().expect("fonts");
        let p = paint(
            &rows(),
            skip,
            Skin::new(&chrome, 1.0),
            &mut font,
            (400.0, 400.0),
        );
        if let Ok(dir) = std::env::var("PORTFOLIO_DUMP") {
            let bytes: Vec<u8> = p.pixels().iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(format!("{dir}/skip{skip}.bin"), bytes).expect("dump");
        }
        p
    }

    #[test]
    fn the_tab_paints_a_panel_with_rows_that_scroll() {
        let (a, b) = (painted(0), painted(1));
        assert_ne!(a.pixels(), b.pixels());
        let ink = |p: &Pixmap| {
            p.pixels()
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
        };
        assert!(
            ink(&a) > 4,
            "text and a picked bar add colours to the panel"
        );
    }
}
