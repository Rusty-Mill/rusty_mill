//! A select as node builders (card #1865): a closed [`select`] trigger that
//! shows the current choice, and the [`select_menu`] popup of options the
//! caller shows under it while it is open. Stateless like the rest of the
//! kit: the caller keeps the choice and whether the menu is open.

use crate::{Entry, Skin, menu};
use rusty_render::{Id, Node, Role, UiText, Weight};

const H: f32 = 28.0;
const PAD: f32 = 10.0;
const GAP: f32 = 8.0;
const RADIUS: f32 = 6.0;
const LABEL_PX: f32 = 13.0;
/// The caret is a stepped triangle, `CARET_W` wide and one step per px high.
const CARET_W: f32 = 8.0;
const CARET_STEPS: u32 = 4;

/// The closed select: one hit and focus target, `id`, exactly `width` px wide
/// (device px, as for [`blocks`](crate::blocks); a zero, negative or
/// non-finite width is an empty, untargeted placeholder) and 28 logical px high,
/// showing `current` on the left, cut with "…" to what the pads and the caret
/// leave (nothing when that is nothing), and a down caret on the right. Open,
/// its edge is the accent.
///
/// Call sites: a settings-page choice (theme, language) and an enum field in
/// the plugin configuration dialog; show [`select_menu`] under it when open.
pub fn select(skin: Skin, font: &UiText, id: Id, width: f32, current: &str, open: bool) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let width = if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    };
    // No width, no target: an invisible control must not be tabbable.
    if width == 0.0 {
        return Node::row().width(0.0).height(H * s);
    }
    let room = width - (2.0 * PAD + GAP + CARET_W) * s;
    let edge = if open { c.accent } else { c.line };
    let face = Node::row()
        .width(width)
        .height(H * s)
        .fill(c.control, RADIUS * s)
        .border(s, edge)
        .id(id)
        .focusable()
        .role(Role::ComboBox, current)
        .expanded(open);
    if room <= 0.0 {
        return face;
    }
    let shown = font.fit(current, Weight::Regular, LABEL_PX * s, room);
    let shown = if font.width(&shown, Weight::Regular, LABEL_PX * s) <= room {
        shown
    } else {
        String::new()
    };
    let side = || Node::row().width(PAD * s);
    face.child(side())
        .child(Node::text(shown, Weight::Regular, LABEL_PX * s, c.text))
        .child(Node::row().grow(1.0))
        .child(caret(skin))
        .child(side())
}

/// A down caret: rows 8, 6, 4, 2 px wide, each centred, in the muted ink,
/// centred on the line.
fn caret(skin: Skin) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let step = |i: u32| {
        let w = CARET_W - 2.0 * i as f32;
        Node::row()
            .height(s)
            .child(Node::row().width(i as f32 * s))
            .child(Node::row().width(w * s).fill(c.muted, 0.0))
    };
    Node::column()
        .width(CARET_W * s)
        .child(Node::row().height((H - CARET_STEPS as f32) / 2.0 * s))
        .children((0..CARET_STEPS).map(step))
}

/// The options of a select as a popup menu: option `i` is target `first + i`,
/// and `selected` is drawn lit. As wide as its widest option, as for [`menu`].
pub fn select_menu(
    skin: Skin,
    font: &UiText,
    first: Id,
    options: &[&str],
    selected: Option<usize>,
) -> Node {
    let entries: Vec<Entry> = options.iter().map(|o| Entry::item(o)).collect();
    menu(skin, font, first, &entries, selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Focus, Input, Key, Route};
    use rusty_render::{Chrome, Frame, Item, Rect, Theme, compose};

    fn setup() -> (Chrome, UiText) {
        (
            Chrome::from_theme(&Theme::default()),
            UiText::embedded().expect("fonts"),
        )
    }

    fn laid(node: &Node, font: &UiText) -> Frame {
        compose(
            &Node::column().child(node.clone()),
            Rect {
                x: 0.0,
                y: 0.0,
                w: 400.0,
                h: 200.0,
            },
            font,
        )
    }

    fn runs(f: &Frame) -> Vec<(String, f32)> {
        f.scene
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Text(t) => Some((t.text.clone(), t.x)),
                _ => None,
            })
            .collect()
    }

    /// The caret's quads: the ones in the muted ink.
    fn caret_quads(f: &Frame, c: &Chrome) -> Vec<Rect> {
        f.scene
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Quad { rect, color, .. } if *color == c.muted => Some(*rect),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_trigger_is_one_target_of_exactly_its_width_and_height() {
        let (c, font) = setup();
        for s in [1.0, 2.0] {
            let skin = Skin::new(&c, s);
            let f = laid(&select(skin, &font, 5, 160.0 * s, "Dark", false), &font);
            assert_eq!(f.focus, vec![5]);
            assert_eq!(f.hits.len(), 1);
            let r = f.hits[0].rect;
            assert!(
                (r.w - 160.0 * s).abs() < 0.01 && (r.h - H * s).abs() < 0.01,
                "{r:?}"
            );
            assert_eq!(runs(&f)[0].0, "Dark");
        }
    }

    #[test]
    fn a_long_choice_is_cut_and_stays_left_of_the_caret() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let long = "A very long theme name that cannot fit in the trigger";
        let f = laid(&select(skin, &font, 5, 120.0, long, false), &font);
        let (text, x) = runs(&f).remove(0);
        assert!(text.ends_with('…'), "{text}");
        let caret_left = caret_quads(&f, &c)
            .iter()
            .map(|r| r.x)
            .fold(f32::MAX, f32::min);
        assert!(
            x + font.width(&text, Weight::Regular, LABEL_PX) <= caret_left,
            "{text}"
        );
    }

    #[test]
    fn the_caret_is_a_triangle_ending_at_the_right_pad() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let f = laid(&select(skin, &font, 5, 120.0, "Dark", false), &font);
        let q = caret_quads(&f, &c);
        let widths: Vec<f32> = q.iter().map(|r| r.w).collect();
        assert_eq!(widths, [8.0, 6.0, 4.0, 2.0]);
        let right = q.iter().map(|r| r.x + r.w).fold(0.0, f32::max);
        assert!((right - (120.0 - PAD)).abs() < 0.01, "{right}");
        let mid = (q[0].y + q[3].y + q[3].h) / 2.0;
        assert!((mid - H / 2.0).abs() < 0.01, "centred on the line: {mid}");
    }

    #[test]
    fn open_draws_the_accent_edge_and_closed_the_line() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let edge = |open| {
            let f = laid(&select(skin, &font, 5, 120.0, "Dark", open), &font);
            f.scene.items.iter().find_map(|i| match i {
                Item::Border { color, .. } => Some(*color),
                _ => None,
            })
        };
        assert_eq!(edge(true), Some(c.accent));
        assert_eq!(edge(false), Some(c.line));
    }

    #[test]
    fn a_trigger_with_no_room_shows_no_words_or_caret_and_stays_in_its_width() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        for width in [34.0, 20.0, 0.0, -5.0, f32::NAN, f32::INFINITY] {
            let f = laid(&select(skin, &font, 5, width, "Dark", false), &font);
            assert!(
                runs(&f).is_empty() && caret_quads(&f, &c).is_empty(),
                "{width}"
            );
            let w = if width.is_finite() {
                width.max(0.0)
            } else {
                0.0
            };
            assert!(f.hits.iter().all(|h| h.rect.w <= w + 0.01), "{width}");
        }
    }

    #[test]
    fn an_empty_width_is_no_target_so_tab_and_activate_skip_it() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        for width in [0.0, -5.0, f32::NAN, f32::NEG_INFINITY, f32::INFINITY] {
            let sibling = Node::row().width(40.0).height(28.0).id(9).focusable();
            let root = Node::column().child(
                Node::row()
                    .child(select(skin, &font, 5, width, "Dark", false))
                    .child(sibling),
            );
            let f = laid(&root, &font);
            assert_eq!(f.focus, vec![9], "{width}");
            assert!(f.hits.iter().all(|h| h.id != 5), "{width}");
            let mut focus = Focus::default();
            assert_eq!(f.route(&mut focus, Input::Key(Key::Next)), None);
            assert_eq!(focus.owner(), Some(9), "tab lands on the visible sibling");
            let mut none = Focus::default();
            assert_eq!(
                f.route(&mut none, Input::Key(Key::Activate)),
                None,
                "{width}"
            );
        }
    }

    #[test]
    fn the_menu_has_one_target_per_option_and_the_selected_one_lit() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let lit = |sel| {
            let f = laid(
                &select_menu(skin, &font, 10, &["Dark", "Light", "Auto"], sel),
                &font,
            );
            let hovers = f
                .scene
                .items
                .iter()
                .filter(|i| matches!(i, Item::Quad { color, .. } if *color == c.hover))
                .count();
            (f.focus, hovers)
        };
        assert_eq!(lit(Some(1)), (vec![10, 11, 12], 1));
        assert_eq!(lit(None).1, 0);
    }
}
