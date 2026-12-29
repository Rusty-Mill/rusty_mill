//! Paints the tab's rows into a pixmap under the strip: one raised panel, a
//! title, then rows scrolled by whole rows. App tabs are drawn in pixels
//! (Nano, 2026-12-07); colours are the chrome's, none is new.

use super::rows::{Row, Tone};
use rusty_board_ui::Flags;
#[cfg(test)]
use rusty_term::gui::Pixmap;
use rusty_term::gui::{Chrome, Frame, Id, Material, Node, Rect, Skin, UiText, Weight, compose};

/// The strip above the view and the view's inset from it and the sides.
pub(super) const STRIP_H: f32 = 52.0;
pub(super) const INSET: f32 = 8.0;
/// The status bar under the view, which the view must stop above.
const RIBBON_H: f32 = 34.0;
const MARGIN: f32 = Skin::MARGIN;
const RADIUS: f32 = 9.0;
const TITLE_PX: f32 = 16.0;
const NAME_PX: f32 = 13.0;
const SMALL_PX: f32 = 12.0;
const ROW_H: f32 = 48.0;
const HEAD_H: f32 = 40.0;
/// How far the title sits in from the edge of its glass bar.
const GLASS_PAD: f32 = 8.0;

/// The id of the target over finding `item`'s row.
pub(super) fn row_id(item: usize) -> Id {
    item as Id + 1
}

/// The finding a target over a row belongs to.
pub(super) fn row_item(id: Id) -> Option<usize> {
    (id as usize).checked_sub(1)
}

/// How many px one row takes at `s`.
pub(super) fn row_px(s: f32) -> f32 {
    ROW_H * s
}

/// The view's size in px for a window `view` px wide and high at `s`.
pub(super) fn size(view: (f32, f32), s: f32) -> (usize, usize) {
    let w = (view.0 - 2.0 * INSET * s).max(1.0);
    let h = (view.1 - (STRIP_H + RIBBON_H + INSET) * s).max(1.0);
    (w.round() as usize, h.round() as usize)
}

/// How many rows fit a view of height `h` px at `s`.
pub(super) fn visible(h: usize, s: f32) -> usize {
    (((h as f32) - (HEAD_H + 2.0 * MARGIN) * s) / (ROW_H * s))
        .floor()
        .max(1.0) as usize
}

/// The tab as a tree for a view of `size` px: one raised panel, a title, then
/// `skip`-th row on, as many as fit. The picked row sits on a bar. With a
/// `panel` material (an opted-in see-through panel, D1142; the flags decide
/// whether it stays) the whole panel is glass over the wash and every row is
/// primary text, as neither `muted`, `dim` nor the accent holds 4.5:1 over the
/// worst backdrop. With
/// `glass` the title is a chrome glass bar over a soft wash, shaped by the
/// flags (opaque under reduced transparency or increased contrast); the rows
/// stay opaque (D1132, card #1947).
pub(super) fn view(
    rows: &[Row],
    skip: usize,
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    glass: Option<Flags>,
    panel: Option<Material>,
    font: &UiText,
    (w, h): (usize, usize),
) -> Node {
    let panel = Chrome::admit(panel, glass);
    let (m, inner) = (MARGIN * s, w as f32 - 2.0 * MARGIN * s);
    let title = Node::text(
        "Portfolio Intelligence",
        Weight::Medium,
        TITLE_PX * s,
        c.text,
    )
    .height(HEAD_H * s);
    let head = match glass {
        Some(f) => {
            let bar = Node::row()
                .child(Node::row().width(GLASS_PAD * s))
                .child(title.grow(1.0));
            padded(
                m,
                c.on_glass(
                    bar,
                    Some(crate::glass::bar_material(c, f)),
                    8.0 * s,
                    (inner, HEAD_H * s),
                    None,
                ),
            )
        }
        None => padded(m, title),
    };
    let body = Node::column()
        .border(s, c.line)
        .child(gap(m))
        .child(head)
        .children(
            rows.iter()
                .skip(skip)
                .take(visible(h, s))
                .map(|row| line(row, Skin::new(c, s), panel.is_some(), font, inner)),
        );
    match panel {
        Some(m) => Node::stack()
            .child(c.wash(w as f32, h as f32))
            .child(body.glass(m, RADIUS * s)),
        None => body.fill(c.base, RADIUS * s),
    }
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
    on_panel: bool,
    font: &UiText,
    inner: f32,
) -> Node {
    let (name, rest) = match row.tone {
        _ if on_panel => (c.text, c.text),
        Tone::Plain => (c.text, c.muted),
        Tone::Notice => (c.accent, c.muted),
        Tone::Dimmed => (c.dim, c.dim),
    };
    let (m, npx, spx) = (MARGIN * s, NAME_PX * s, SMALL_PX * s);
    let mut out = Node::stack().height(ROW_H * s);
    if let Some(item) = row.item {
        out = out.id(row_id(item));
    }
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

/// The tab laid out for a window `view_px` px wide and high: what is on
/// screen and what a click on it means.
pub(super) fn frame(
    rows: &[Row],
    skip: usize,
    look: Skin,
    glass: Option<Flags>,
    panel: Option<Material>,
    font: &UiText,
    view_px: (f32, f32),
) -> Frame {
    let (w, h) = size(view_px, look.scale);
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        w: w as f32,
        h: h as f32,
    };
    compose(
        &view(rows, skip, look, glass, panel, font, (w, h)),
        whole,
        font,
    )
}

/// The tab on a fresh pixmap with the CPU backend.
#[cfg(test)]
pub(super) fn paint(
    rows: &[Row],
    skip: usize,
    look: Skin,
    glass: Option<Flags>,
    font: &mut UiText,
    view_px: (f32, f32),
) -> Pixmap {
    let laid = frame(rows, skip, look, glass, None, font, view_px);
    let (w, h) = size(view_px, look.scale);
    let mut out = Pixmap::clear(w, h);
    laid.scene.paint(&mut out, font);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_term::gui::{Item, Material};

    #[test]
    fn the_view_stops_above_the_status_bar() {
        assert_eq!(size((900.0, 1000.0), 1.0), (884, 906));
    }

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
        paint(
            &rows(),
            skip,
            Skin::new(&chrome, 1.0),
            None,
            &mut font,
            (400.0, 400.0),
        )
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

    /// The painter this module had before the tree: every item placed by hand.
    /// Kept so the tree is held to its exact pixels.
    fn reference(
        rows: &[Row],
        skip: usize,
        Skin {
            chrome: c,
            scale: s,
        }: Skin,
        font: &mut UiText,
        view: (f32, f32),
    ) -> Pixmap {
        let (w, h) = size(view, s);
        let mut out = Pixmap::clear(w, h);
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: w as f32,
            h: h as f32,
        };
        out.fill(whole, RADIUS * s, c.base);
        out.border(whole, RADIUS * s, s, c.line);
        let (x, inner) = (MARGIN * s, w as f32 - 2.0 * MARGIN * s);
        let px = TITLE_PX * s;
        out.text(
            font,
            "Portfolio Intelligence",
            Weight::Medium,
            px,
            x,
            MARGIN * s + HEAD_H * s / 2.0 + font.centre_drop(px),
            c.text,
        );
        let top = (MARGIN + HEAD_H) * s;
        for (i, row) in rows.iter().skip(skip).take(visible(h, s)).enumerate() {
            let y = top + i as f32 * ROW_H * s;
            if row.picked {
                let bar = Rect {
                    x: 6.0 * s,
                    y: y - 2.0 * s,
                    w: w as f32 - 12.0 * s,
                    h: ROW_H * s - 4.0 * s,
                };
                out.fill(bar, 6.0 * s, c.raised);
            }
            let (name, rest) = match row.tone {
                Tone::Plain => (c.text, c.muted),
                Tone::Notice => (c.accent, c.muted),
                Tone::Dimmed => (c.dim, c.dim),
            };
            let (npx, spx) = (NAME_PX * s, SMALL_PX * s);
            let title = font.fit(&row.title, Weight::Medium, npx, inner);
            out.text(
                font,
                &title,
                Weight::Medium,
                npx,
                x,
                y + 14.0 * s + font.centre_drop(npx),
                name,
            );
            if !row.detail.is_empty() {
                let detail = font.fit(&row.detail, Weight::Regular, spx, inner);
                out.text(
                    font,
                    &detail,
                    Weight::Regular,
                    spx,
                    x,
                    y + 34.0 * s + font.centre_drop(spx),
                    rest,
                );
            }
        }
        out
    }

    #[test]
    fn the_tree_paints_exactly_what_the_hand_placed_painter_did() {
        let theme = rusty_term::core::Theme::default();
        let chrome = rusty_term::gui::Chrome::from_theme(&theme);
        let mut font = UiText::embedded().expect("fonts");
        for skip in 0..rows().len() {
            let look = Skin::new(&chrome, 1.5);
            let view = (400.0, 400.0);
            let want = reference(&rows(), skip, look, &mut font, view);
            let got = paint(&rows(), skip, look, None, &mut font, view);
            assert_eq!(got.pixels(), want.pixels(), "skip {skip}");
        }
    }

    fn glass_scene(flags: Option<Flags>) -> Vec<Item> {
        let chrome = rusty_term::gui::Chrome::from_theme(&rusty_term::core::Theme::default());
        let font = UiText::embedded().expect("fonts");
        frame(
            &rows(),
            0,
            Skin::new(&chrome, 1.0),
            flags,
            None,
            &font,
            (400.0, 400.0),
        )
        .scene
        .items
    }

    /// The scene with `panel` as the opted-in panel material, under `flags`.
    fn panel_scene(flags: Option<Flags>, panel: Option<Material>) -> Vec<Item> {
        let chrome = rusty_term::gui::Chrome::from_theme(&rusty_term::core::Theme::default());
        let font = UiText::embedded().expect("fonts");
        frame(
            &rows(),
            0,
            Skin::new(&chrome, 1.0),
            flags,
            panel,
            &font,
            (400.0, 400.0),
        )
        .scene
        .items
    }

    fn see_through() -> Option<Material> {
        let chrome = rusty_term::gui::Chrome::from_theme(&rusty_term::core::Theme::default());
        chrome.panel(Flags::default(), 0.8, true)
    }

    /// An opted-in panel is one more glass surface at the asked opacity and
    /// the base fill is gone; a panel with no glass flags, or under reduced
    /// transparency or contrast, is the plain tab however it was given.
    #[test]
    fn an_opted_in_panel_is_glass_and_the_flags_or_no_glass_keep_the_plain_tab() {
        let on = Some(Flags::default());
        let plain = panel_scene(on, None);
        let got = panel_scene(on, see_through());
        assert_eq!(glass_of(&got).len(), glass_of(&plain).len() + 1);
        assert!(glass_of(&got).iter().any(|m| m.opacity == 0.8));
        assert_eq!(panel_scene(None, see_through()), panel_scene(None, None));
        for off in [
            Flags {
                reduce_transparency: true,
                ..Flags::default()
            },
            Flags {
                high_contrast: true,
                ..Flags::default()
            },
        ] {
            let any = Some(Material {
                opacity: 0.5,
                ..glass_of(&got)[0]
            });
            assert_eq!(panel_scene(Some(off), any), panel_scene(Some(off), None));
        }
    }

    /// Every row is primary text on the panel: `muted`, `dim` and the accent
    /// do not hold the floor over the worst backdrop. The plain tab uses them.
    #[test]
    fn text_on_an_opted_in_panel_is_primary_only() {
        let chrome = rusty_term::gui::Chrome::from_theme(&rusty_term::core::Theme::default());
        let off_text = |items: &[Item]| {
            items
                .iter()
                .filter(|i| {
                    matches!(i, Item::Text(t)
                        if t.color == chrome.muted || t.color == chrome.dim || t.color == chrome.accent)
                })
                .count()
        };
        let on = Some(Flags::default());
        assert_eq!(off_text(&panel_scene(on, see_through())), 0);
        assert!(off_text(&panel_scene(on, None)) > 0);
    }

    /// The title keeps 4.5:1 over what is really composed behind it, the bar
    /// over its panel or wash, at both scales: opaque panel, admitted
    /// see-through panel, and the opaque accessibility flags.
    #[test]
    fn the_title_holds_the_floor_over_its_composed_backdrop() {
        let chrome = rusty_term::gui::Chrome::from_theme(&rusty_term::core::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        let reduced = Flags {
            reduce_transparency: true,
            ..Flags::default()
        };
        let contrast = Flags {
            high_contrast: true,
            ..Flags::default()
        };
        for flags in [Flags::default(), reduced, contrast] {
            for panel in [None, see_through()] {
                for s in [1.0_f32, 2.0] {
                    let view_px = (400.0 * s, 400.0 * s);
                    let look = Skin::new(&chrome, s);
                    let mut laid =
                        frame(&rows(), 0, look, Some(flags), panel, &font, view_px).scene;
                    let ink = laid.items.iter().find_map(|i| match i {
                        Item::Text(t) if t.color == chrome.text => Some(t.color),
                        _ => None,
                    });
                    let ink = ink.expect("the title is drawn in primary text");
                    laid.items.retain(|i| !matches!(i, Item::Text(_)));
                    let (w, h) = size(view_px, s);
                    let mut behind = Pixmap::clear(w, h);
                    laid.paint(&mut behind, &mut font);
                    // The title bar's box, clear of its rounded ends.
                    let (left, right) = (
                        ((MARGIN + 12.0) * s) as usize,
                        w - ((MARGIN + 12.0) * s) as usize,
                    );
                    let worst = (((MARGIN + 4.0) * s) as usize
                        ..((MARGIN + HEAD_H - 4.0) * s) as usize)
                        .flat_map(|y| behind.pixels()[y * w + left..y * w + right].iter())
                        .map(|&p| rusty_term::core::contrast_ratio(ink, p & 0xFF_FFFF))
                        .fold(f32::MAX, f32::min);
                    assert!(worst >= 4.5, "{flags:?} {panel:?} at {s}x: {worst}");
                }
            }
        }
    }

    fn glass_of(items: &[Item]) -> Vec<Material> {
        items
            .iter()
            .filter_map(|i| match i {
                Item::Glass { material, .. } => Some(*material),
                _ => None,
            })
            .collect()
    }

    /// The title bar is the one glass surface: the plain tab has none.
    #[test]
    fn glass_is_one_bar_over_the_title_and_the_plain_tab_has_none() {
        assert!(glass_of(&glass_scene(None)).is_empty());
        let on = glass_of(&glass_scene(Some(Flags::default())));
        assert_eq!(on.len(), 1);
        assert!(on[0].opacity < 1.0);
    }

    /// Reduced transparency and increased contrast make the bar opaque, and
    /// an opaque bar has no wash behind it (nothing would show it).
    #[test]
    fn reduced_transparency_and_contrast_make_the_bar_opaque() {
        let plain = glass_scene(None).len();
        for f in [
            Flags {
                reduce_transparency: true,
                ..Flags::default()
            },
            Flags {
                high_contrast: true,
                ..Flags::default()
            },
        ] {
            let items = glass_scene(Some(f));
            let bars = glass_of(&items);
            assert_eq!(bars.len(), 1);
            assert_eq!((bars[0].opacity, bars[0].blur), (1.0, 0.0));
            assert_eq!(items.len(), plain + 1, "the bar and no wash");
        }
        assert!(glass_scene(Some(Flags::default())).len() > plain + 1);
    }

    /// On the CPU the glass tab differs from the plain one in the title bar
    /// and nowhere else: the rows stay opaque.
    #[test]
    fn glass_changes_only_the_title_bar() {
        let chrome = rusty_term::gui::Chrome::from_theme(&rusty_term::core::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        let look = Skin::new(&chrome, 1.0);
        let view = (400.0, 400.0);
        let plain = paint(&rows(), 0, look, None, &mut font, view);
        let glass = paint(&rows(), 0, look, Some(Flags::default()), &mut font, view);
        assert_eq!((plain.width, plain.height), (glass.width, glass.height));
        let w = plain.width;
        // The bar is the panel margin in, HEAD_H high, under the top margin.
        let (top, bottom) = (MARGIN as usize, (MARGIN + HEAD_H) as usize);
        let moved = |i: usize| plain.pixels()[i] != glass.pixels()[i];
        let outside = (0..plain.pixels().len())
            .filter(|&i| !(top..bottom).contains(&(i / w)))
            .filter(|&i| moved(i))
            .count();
        assert_eq!(outside, 0, "pixels moved outside the title bar");
        let inside = ((top * w)..(bottom * w)).filter(|&i| moved(i)).count();
        assert!(inside > 0, "the glass bar drew nothing different");
    }
}
