//! Form rows as node builders (card #1865): the settings-page line, a label
//! (with an optional hint under it) on the left and its control on the right,
//! and a titled section that stacks them. The caller keeps every value; the
//! control is any node (a [`checkbox`](crate::checkbox), a
//! [`button`](crate::button), a text field) and keeps its own ids.

use crate::Skin;
use rusty_render::{Node, Weight};

const ROW_H: f32 = 36.0;
const HINT_ROW_H: f32 = 52.0;
const LABEL_PX: f32 = 13.0;
const HINT_PX: f32 = 11.0;
/// The height the kit's controls have; a form row centres a control of this height.
const CONTROL_H: f32 = 28.0;
const LABEL_LINE: f32 = 20.0;
const HINT_LINE: f32 = 16.0;
const TITLE_PX: f32 = 12.0;
const TITLE_H: f32 = 28.0;
const GAP: f32 = 8.0;
const PAD: f32 = 12.0;
const RULE: f32 = 1.0;

/// One form line, as wide as its parent: `label` in primary text on the
/// left, an optional `hint` under it in muted text, and `control` on the
/// right at its own size. The line is 36 logical px high, or 52 with a hint;
/// the control should be 28 high like the kit's own, and is centred on the
/// line as is the label. The label takes the room the control leaves; a long
/// one is clipped, not wrapped.
///
/// Call sites: the settings page and the plugin configuration dialog.
pub fn form_row(skin: Skin, label: &str, hint: Option<&str>, control: Node) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    // The gap also falls beside each side spacer, so the edge is PAD in all.
    let side = || Node::row().width((PAD - GAP) * s);
    let line = |h: f32, text: Node| Node::row().height(h * s).child(text);
    let label = Node::text(label, Weight::Regular, LABEL_PX * s, c.text);
    let (height, words) = match hint {
        None => (ROW_H, Node::column().grow(1.0).child(line(ROW_H, label))),
        Some(h) => {
            let hint = Node::text(h, Weight::Regular, HINT_PX * s, c.muted);
            let top = (HINT_ROW_H - LABEL_LINE - HINT_LINE) / 2.0;
            let words = Node::column()
                .grow(1.0)
                .child(Node::row().height(top * s))
                .child(line(LABEL_LINE, label))
                .child(line(HINT_LINE, hint));
            (HINT_ROW_H, words)
        }
    };
    let slot = Node::column()
        .child(Node::row().height((height - CONTROL_H) / 2.0 * s))
        .child(control);
    Node::row()
        .height(height * s)
        .gap(GAP * s)
        .child(side())
        .child(words)
        .child(slot)
        .child(side())
}

/// A titled group of [`form_row`]s: `title` in muted text, then the rows
/// with a hairline between each pair. No rows is just the title.
pub fn form_section(skin: Skin, title: &str, rows: impl IntoIterator<Item = Node>) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let heading = Node::row()
        .height(TITLE_H * s)
        .child(Node::row().width(PAD * s))
        .child(Node::text(title, Weight::Medium, TITLE_PX * s, c.muted));
    let rule = || Node::row().height(RULE * s).fill(c.line, 0.0);
    let mut section = Node::column().child(heading);
    for (i, row) in rows.into_iter().enumerate() {
        if i > 0 {
            section = section.child(rule());
        }
        section = section.child(row);
    }
    section
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checkbox;
    use rusty_render::{Chrome, Frame, Item, Rect, Theme, UiText, compose};

    fn laid(root: &Node, font: &UiText) -> Frame {
        // Under a column, as in an app: a root fills its bounds whatever its size.
        compose(
            &Node::column().child(root.clone()),
            Rect {
                x: 0.0,
                y: 0.0,
                w: 300.0,
                h: 200.0,
            },
            font,
        )
    }

    fn setup() -> (Chrome, UiText) {
        (
            Chrome::from_theme(&Theme::default()),
            UiText::embedded().expect("fonts"),
        )
    }

    fn texts(f: &Frame) -> Vec<(String, u32, f32)> {
        f.scene
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Text(t) => Some((t.text.clone(), t.color, t.baseline)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_control_sits_at_the_right_edge_and_keeps_its_target() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let control = checkbox(skin, &font, 9, "On", true);
        let f = laid(&form_row(skin, "Wrap lines", None, control), &font);
        assert_eq!(f.focus, vec![9]);
        let hit = f.hits.iter().find(|h| h.id == 9).expect("control").rect;
        assert!(
            (hit.x + hit.w - (300.0 - PAD)).abs() < 0.01,
            "right pad: {hit:?}"
        );
        assert!(texts(&f).iter().any(|(t, ..)| t == "Wrap lines"));
    }

    #[test]
    fn a_hint_makes_the_row_taller_and_is_muted_under_a_primary_label() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let height = |hint| {
            let control = Node::row().width(20.0).height(28.0).id(1);
            // A probe right under the row: its top is the row's height.
            let root = Node::column()
                .child(form_row(skin, "Wrap lines", hint, control))
                .child(Node::row().id(99).height(1.0));
            let f = compose(
                &root,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 300.0,
                    h: 200.0,
                },
                &font,
            );
            let probe = f.hits.iter().find(|h| h.id == 99).expect("probe");
            let ctl = f.hits.iter().find(|h| h.id == 1).expect("control").rect;
            assert!(
                (ctl.y + ctl.h / 2.0 - probe.rect.y / 2.0).abs() < 0.01,
                "control centred in a {}px row",
                probe.rect.y
            );
            (probe.rect.y, texts(&f))
        };
        let (plain_h, plain) = height(None);
        let (hint_h, hinted) = height(Some("Soft wrap long lines"));
        assert_eq!((plain_h, hint_h), (ROW_H, HINT_ROW_H));
        assert_eq!(plain.len(), 1);
        assert_eq!(hinted.len(), 2);
        let ink = |v: &[(String, u32, f32)], what: &str| {
            v.iter()
                .find(|(t, ..)| t == what)
                .map(|(_, col, _)| *col)
                .expect("text")
        };
        assert_eq!(ink(&hinted, "Wrap lines"), c.text);
        assert_eq!(ink(&hinted, "Soft wrap long lines"), c.muted);
        let y = |what: &str| {
            hinted
                .iter()
                .find(|(t, ..)| t == what)
                .map(|(_, _, y)| *y)
                .expect("text")
        };
        assert!(
            y("Wrap lines") < y("Soft wrap long lines"),
            "hint under label"
        );
    }

    #[test]
    fn a_plain_label_is_centred_in_its_line_at_both_scales() {
        let (c, font) = setup();
        for s in [1.0, 2.0] {
            let skin = Skin::new(&c, s);
            let control = Node::row().width(20.0 * s).height(28.0 * s).id(1);
            let f = laid(&form_row(skin, "Wrap lines", None, control), &font);
            let line = Rect {
                y: 0.0,
                h: ROW_H * s,
                ..f.hits[0].rect
            };
            let want = line.y + line.h / 2.0 + font.centre_drop(LABEL_PX * s);
            let got = texts(&f)[0].2;
            assert!(
                (got - want).abs() < 0.5,
                "label baseline {got} vs {want} at {s}x"
            );
            let ctl = f.hits[0].rect;
            assert!(
                (ctl.y + ctl.h / 2.0 - line.h / 2.0).abs() < 0.5,
                "control centred at {s}x"
            );
        }
    }

    #[test]
    fn a_section_has_a_hairline_between_rows_and_none_around_them() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let row = |i: u32| form_row(skin, "Row", None, Node::row().width(10.0).id(i).focusable());
        let rules = |n: u32| {
            let f = laid(&form_section(skin, "Editor", (0..n).map(row)), &font);
            let rules = f
                .scene
                .items
                .iter()
                .filter(|i| matches!(i, Item::Quad { rect, .. } if rect.h == RULE))
                .count();
            (rules, f.focus.len(), texts(&f).len())
        };
        assert_eq!(rules(0), (0, 0, 1), "just the title");
        assert_eq!(rules(1), (0, 1, 2));
        assert_eq!(rules(3), (2, 3, 4));
    }
}
