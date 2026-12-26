//! Form rows as node builders (card #1865): the settings-page line, a label
//! (with an optional hint under it) on the left and its control on the right,
//! and a titled section that stacks them. The caller keeps every value; the
//! control is any node (a [`checkbox`](crate::checkbox), a
//! [`button`](crate::button), a text field) and keeps its own ids.

use crate::Skin;
use rusty_render::{Node, UiText, Weight};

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

/// `s` cut to fit `room` px, with "…"; empty when even that does not fit.
fn cut(font: &UiText, s: &str, weight: Weight, px: f32, room: f32) -> String {
    let cut = font.fit(s, weight, px, room);
    if font.width(&cut, weight, px) <= room {
        cut
    } else {
        String::new()
    }
}

/// One form line exactly `width` px wide (device px, as for
/// [`blocks`](crate::blocks)): `label` in primary text on the left, an
/// optional `hint` under it in muted text, and `control` on the right in a
/// slot `control_w` px wide, which the control must not exceed. The line is
/// 36 logical px high, or 52 with a hint; the control should be 28 high like
/// the kit's own, and is centred on the line as is the label.
///
/// Nothing leaves `width`: the label and hint get what the pads, the gap and
/// the slot leave, and are cut to it with "…" (none when nothing is left).
/// The least width that holds the control is `control_w + 2 * pad` (24 px at
/// 1x); a row narrower than that, or with a non-finite or negative size,
/// is an empty line of that width (no control, so no hit outside it).
///
/// Call sites: the settings page and the plugin configuration dialog.
pub fn form_row(
    skin: Skin,
    font: &UiText,
    width: f32,
    label: &str,
    hint: Option<&str>,
    control: Node,
    control_w: f32,
) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let height = if hint.is_some() { HINT_ROW_H } else { ROW_H };
    let sound = width.is_finite()
        && control_w.is_finite()
        && control_w >= 0.0
        && width >= control_w + 2.0 * PAD * s;
    if !sound {
        let width = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        return Node::row().width(width).height(height * s);
    }
    // The gap also falls beside each side spacer, so the edge is PAD in all.
    let side = || Node::row().width((PAD - GAP) * s);
    let room = width - (2.0 * PAD + GAP) * s - control_w;
    // No room for words: drop their column and its gap.
    let words_fit = room > 0.0;
    let line = |h: f32, text: Node| Node::row().height(h * s).child(text);
    let label = Node::text(
        cut(font, label, Weight::Regular, LABEL_PX * s, room),
        Weight::Regular,
        LABEL_PX * s,
        c.text,
    );
    let words = match hint {
        None => Node::column().width(room).child(line(ROW_H, label)),
        Some(h) => {
            let h = cut(font, h, Weight::Regular, HINT_PX * s, room);
            let hint = Node::text(h, Weight::Regular, HINT_PX * s, c.muted);
            let top = (HINT_ROW_H - LABEL_LINE - HINT_LINE) / 2.0;
            Node::column()
                .width(room)
                .child(Node::row().height(top * s))
                .child(line(LABEL_LINE, label))
                .child(line(HINT_LINE, hint))
        }
    };
    let slot = Node::column()
        .width(control_w)
        .child(Node::row().height((height - CONTROL_H) / 2.0 * s))
        .child(control);
    // Without words a growing spacer takes their place and the left pad, so
    // the control still ends at the right pad.
    let (lead, words) = if words_fit {
        (side(), Some(words))
    } else {
        (Node::row().grow(1.0), None)
    };
    let row = Node::row()
        .width(width)
        .height(height * s)
        .gap(GAP * s)
        .child(lead);
    let row = match words {
        Some(w) => row.child(w),
        None => row,
    };
    row.child(slot).child(side())
}

/// What one line of a [`form_section`] holds: the arguments of [`form_row`]
/// after the width.
pub struct FormItem<'a> {
    pub label: &'a str,
    pub hint: Option<&'a str>,
    pub control: Node,
    pub control_w: f32,
}

/// A titled group of form rows exactly `width` px wide: `title` in muted
/// text (cut to fit), then one [`form_row`] per item, built at that width, with
/// a hairline between each pair. No items is just the title.
pub fn form_section<'a>(
    skin: Skin,
    font: &UiText,
    width: f32,
    title: &str,
    items: impl IntoIterator<Item = FormItem<'a>>,
) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let width = if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    };
    let heading = Node::row()
        .height(TITLE_H * s)
        .child(Node::row().width(PAD * s))
        .child(Node::text(
            cut(
                font,
                title,
                Weight::Medium,
                TITLE_PX * s,
                (width - 2.0 * PAD * s).max(0.0),
            ),
            Weight::Medium,
            TITLE_PX * s,
            c.muted,
        ));
    let rule = || Node::row().height(RULE * s).fill(c.line, 0.0);
    let mut section = Node::column().width(width).child(heading);
    for (i, item) in items.into_iter().enumerate() {
        let FormItem {
            label,
            hint,
            control,
            control_w,
        } = item;
        let row = form_row(skin, font, width, label, hint, control, control_w);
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

    const CW: f32 = 60.0;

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
        let f = laid(
            &form_row(skin, &font, 300.0, "Wrap lines", None, control, CW),
            &font,
        );
        assert_eq!(f.focus, vec![9]);
        let hit = f.hits.iter().find(|h| h.id == 9).expect("control").rect;
        assert!(
            hit.x + hit.w <= 300.0 - PAD + 0.01 && hit.x >= 300.0 - PAD - CW - 0.01,
            "inside the slot at the right pad: {hit:?}"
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
                .child(form_row(
                    skin,
                    &font,
                    300.0,
                    "Wrap lines",
                    hint,
                    control,
                    CW,
                ))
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
            let f = laid(
                &form_row(skin, &font, 300.0, "Wrap lines", None, control, CW),
                &font,
            );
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
        let item = |i: u32| FormItem {
            label: "Row",
            hint: None,
            control: Node::row().width(10.0).id(i).focusable(),
            control_w: CW,
        };
        let rules = |n: u32| {
            let f = laid(
                &form_section(skin, &font, 300.0, "Editor", (0..n).map(item)),
                &font,
            );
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

    /// The label's painted right edge: its x plus its measured width.
    fn label_edge(f: &Frame, font: &UiText, label: &str) -> f32 {
        f.scene
            .items
            .iter()
            .find_map(|i| match i {
                Item::Text(t) if t.text.starts_with(label) || t.text.ends_with('…') => {
                    Some(t.x + font.width(&t.text, t.weight, t.px))
                }
                _ => None,
            })
            .expect("label")
    }

    #[test]
    fn long_words_are_cut_to_the_room_and_never_reach_the_control() {
        let (c, font) = setup();
        let long = "A very long setting name that cannot possibly fit beside its control";
        for s in [1.0, 2.0] {
            let skin = Skin::new(&c, s);
            for (width, hint) in [(200.0, None), (140.0, Some(long)), (120.0, Some(long))] {
                let w = width * s;
                let control = Node::row().width(CW * s).height(28.0 * s).id(7);
                let root =
                    Node::column().child(form_row(skin, &font, w, long, hint, control, CW * s));
                let f = compose(
                    &root,
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        w: 400.0 * s,
                        h: 200.0 * s,
                    },
                    &font,
                );
                let ctl = f.hits.iter().find(|h| h.id == 7).expect("control").rect;
                assert!(
                    ctl.x + ctl.w <= w - PAD * s + 0.01,
                    "control in the row at {width}: {ctl:?}"
                );
                for (text, ..) in texts(&f) {
                    assert!(text.ends_with('…'), "cut: {text}");
                }
                for i in &f.scene.items {
                    if let Item::Text(t) = i {
                        let edge = t.x + font.width(&t.text, t.weight, t.px);
                        assert!(
                            edge <= ctl.x - GAP * s + 0.5,
                            "text {:?} ends {edge} over the control at {}",
                            t.text,
                            ctl.x
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_label_that_fits_is_left_whole() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let control = Node::row().width(CW).height(28.0).id(7);
        let f = laid(
            &form_row(skin, &font, 300.0, "Wrap lines", None, control, CW),
            &font,
        );
        assert_eq!(texts(&f)[0].0, "Wrap lines");
        assert!(label_edge(&f, &font, "Wrap") < 300.0 - PAD - CW);
    }

    #[test]
    fn a_row_too_narrow_for_its_words_drops_them_and_keeps_the_control_at_the_pad() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        for width in [2.0 * PAD + CW, 90.0, 95.0, 100.0] {
            let control = Node::row().width(CW).height(28.0).id(7);
            let row = form_row(skin, &font, width, "Wrap lines", None, control, CW);
            let f = laid(&row, &font);
            assert!(
                texts(&f).iter().all(|(t, ..)| t.is_empty()),
                "{:?}",
                texts(&f)
            );
            let ctl = f.hits.iter().find(|h| h.id == 7).expect("control").rect;
            assert!(
                (ctl.x + ctl.w - (width - PAD)).abs() < 0.01,
                "right pad at {width}: {ctl:?}"
            );
        }
    }

    #[test]
    fn a_long_section_title_is_cut_to_the_width() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let title = "An extremely long section title that overruns a narrow panel";
        let f = laid(&form_section(skin, &font, 120.0, title, []), &font);
        let (cut, ..) = &texts(&f)[0];
        assert!(cut.ends_with('…'));
        assert!(PAD + font.width(cut, Weight::Medium, TITLE_PX) <= 120.0 + 0.01);
    }

    #[test]
    fn a_row_under_slot_plus_pads_is_an_empty_line_with_no_control_outside_it() {
        let (c, font) = setup();
        for s in [1.0, 2.0] {
            let skin = Skin::new(&c, s);
            let least = CW * s + 2.0 * PAD * s;
            for width in [least - 0.5, CW * s, 0.0, -5.0, f32::NAN, f32::INFINITY] {
                let control = Node::row().width(CW * s).height(28.0 * s).id(7).focusable();
                let row = form_row(skin, &font, width, "Wrap lines", None, control, CW * s);
                let f = laid(&row, &font);
                assert!(
                    f.hits.is_empty() && f.focus.is_empty(),
                    "{width}: {:?}",
                    f.hits
                );
                assert!(texts(&f).is_empty(), "{width}");
            }
            // The least width itself still holds the control, inside it.
            let control = Node::row().width(CW * s).height(28.0 * s).id(7);
            let f = laid(
                &form_row(skin, &font, least, "Wrap lines", None, control, CW * s),
                &font,
            );
            let ctl = f.hits.iter().find(|h| h.id == 7).expect("control").rect;
            assert!(ctl.x >= -0.01 && ctl.x + ctl.w <= least + 0.01, "{ctl:?}");
        }
    }

    #[test]
    fn a_section_builds_every_row_at_its_own_width() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let items = (0..2).map(|i| FormItem {
            label: "A long setting name that cannot fit in a narrow section",
            hint: Some("and a hint that cannot fit either, however long it runs"),
            control: Node::row().width(CW).height(28.0).id(i),
            control_w: CW,
        });
        let f = laid(&form_section(skin, &font, 150.0, "Editor", items), &font);
        for h in &f.hits {
            assert!(h.rect.x + h.rect.w <= 150.0 - PAD + 0.01, "{:?}", h.rect);
        }
        assert_eq!(f.hits.len(), 2);
    }
}
