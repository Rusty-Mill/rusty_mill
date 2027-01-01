//! Menus and dialogs as node builders (card #1865): like the rest of the kit,
//! stateless. The caller keeps which entry is lit and rebuilds the tree.

use crate::Skin;
use rusty_render::{Id, Node, Role, UiText, Weight};

const ROW_H: f32 = 26.0;
const RULE_H: f32 = 9.0;
const PAD: f32 = 10.0;
const EDGE: f32 = 4.0;
const RADIUS: f32 = 8.0;
const LABEL_PX: f32 = 13.0;
const TITLE_PX: f32 = 15.0;
const BUTTON_H: f32 = 28.0;
const BUTTON_PAD: f32 = 14.0;
const DIALOG_MIN_W: f32 = 360.0;
const DIALOG_PAD: f32 = 16.0;
const GAP: f32 = 8.0;

/// One line of a [`menu`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry<'a> {
    /// A command: `hint` is its shortcut text, shown right-aligned.
    Item {
        label: &'a str,
        hint: &'a str,
        enabled: bool,
    },
    /// A divider.
    Rule,
}

impl<'a> Entry<'a> {
    /// An enabled item with no shortcut hint.
    pub fn item(label: &'a str) -> Self {
        Self::Item {
            label,
            hint: "",
            enabled: true,
        }
    }

    /// The same item with a shortcut `hint`.
    pub fn hint(self, hint: &'a str) -> Self {
        match self {
            Self::Item { label, enabled, .. } => Self::Item {
                label,
                hint,
                enabled,
            },
            Self::Rule => self,
        }
    }

    /// The same item, muted and without a target when `enabled` is false.
    pub fn enabled(self, enabled: bool) -> Self {
        match self {
            Self::Item { label, hint, .. } => Self::Item {
                label,
                hint,
                enabled,
            },
            Self::Rule => self,
        }
    }
}

/// `first + i` as an id, or none when it would overflow `Id`.
fn id_at(first: Id, i: usize) -> Option<Id> {
    Id::try_from(i).ok().and_then(|i| first.checked_add(i))
}

/// A popup menu: entry `i` is a hit and focus target `first + i` unless it is
/// a rule or disabled (or its id would overflow). `lit` is the hovered or
/// keyboard-selected entry, drawn on the accent-free hover tone. As wide as
/// the widest label and hint (measured with `font`) and the padding.
pub fn menu(skin: Skin, font: &UiText, first: Id, entries: &[Entry], lit: Option<usize>) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let width_of = |text: &str| font.width(text, Weight::Regular, LABEL_PX * s);
    let widest = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Item { label, hint, .. } => Some(width_of(label) + width_of(hint)),
            Entry::Rule => None,
        })
        .fold(0.0_f32, f32::max);
    let w = widest + (2.0 * PAD + GAP * 3.0) * s;
    let line = |i: usize, e: &Entry| match *e {
        Entry::Rule => Node::stack()
            .height(RULE_H * s)
            .child(Node::row().fill(c.line, 0.0).inset(
                PAD * s,
                (RULE_H / 2.0).floor() * s,
                PAD * s,
                (RULE_H / 2.0).ceil() * s - s,
            )),
        Entry::Item {
            label,
            hint,
            enabled,
        } => {
            let ink = if enabled { c.text } else { c.dim };
            // Spacers, not `pad`, which would also squeeze the text box vertically.
            let side = || Node::row().width(PAD * s);
            let mut row = Node::row()
                .height(ROW_H * s)
                .child(side())
                .child(Node::text(label, Weight::Regular, LABEL_PX * s, ink))
                .child(Node::row().grow(1.0))
                .child(Node::text(hint, Weight::Regular, LABEL_PX * s, c.muted))
                .child(side());
            if lit == Some(i) && enabled {
                row = row.fill(c.hover, (RADIUS - EDGE).max(2.0) * s);
            }
            match id_at(first, i).filter(|_| enabled) {
                Some(id) => row.id(id).focusable().role(Role::MenuItem, label),
                None => row,
            }
        }
    };
    Node::column()
        .width(w + 2.0 * EDGE * s)
        .pad(EDGE * s)
        .fill(c.raised, RADIUS * s)
        .border(s, c.line)
        .children(entries.iter().enumerate().map(|(i, e)| line(i, e)))
}

/// A push button: one hit and focus target, `id`, as wide as its `label`
/// (measured with `font`) and the padding. `primary` is the accent button.
pub fn button(skin: Skin, font: &UiText, id: Id, label: &str, primary: bool) -> Node {
    face(skin, font, label, primary)
        .id(id)
        .focusable()
        .role(Role::Button, label)
}

/// A button's width: its label and the padding.
fn button_w(skin: Skin, font: &UiText, label: &str) -> f32 {
    font.width(label, Weight::Medium, LABEL_PX * skin.scale) + 2.0 * BUTTON_PAD * skin.scale
}

/// A button's look with no target.
fn face(skin: Skin, font: &UiText, label: &str, primary: bool) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let w = button_w(skin, font, label);
    let (back, ink) = if primary {
        (c.accent, c.on_accent)
    } else {
        (c.control, c.text)
    };
    Node::stack()
        .width(w)
        .height(BUTTON_H * s)
        .fill(back, 6.0 * s)
        .child(Node::text(label, Weight::Medium, LABEL_PX * s, ink).inset(
            BUTTON_PAD * s,
            0.0,
            BUTTON_PAD * s,
            0.0,
        ))
}

/// A dialog panel: `title`, `body` lines (wrap them first, e.g. with
/// [`crate::wrap`]), and a right-aligned row of `buttons`, button `i` being
/// target `first + i`. The `primary` button is drawn in the accent; an index
/// past the last button marks none. The panel is as wide as its widest
/// line or its button row (measured with `font`), and at least 360 logical
/// px, so nothing leaves it. It is only the panel: it does not trap focus or
/// block events behind it; the caller routes input to it while it is open.
pub fn dialog(
    skin: Skin,
    font: &UiText,
    first: Id,
    title: &str,
    body: &[&str],
    buttons: &[&str],
    primary: usize,
) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let button_at = |i: usize, label: &&str| {
        let b = face(skin, font, label, i == primary);
        match id_at(first, i) {
            Some(id) => b.id(id).focusable().role(Role::Button, *label),
            None => b,
        }
    };
    let buttons_w = buttons.iter().map(|l| button_w(skin, font, l)).sum::<f32>()
        + GAP * s * buttons.len().saturating_sub(1) as f32;
    let widest = body
        .iter()
        .map(|l| font.width(l, Weight::Regular, LABEL_PX * s))
        .chain([font.width(title, Weight::Medium, TITLE_PX * s), buttons_w])
        .fold(0.0_f32, f32::max);
    let width = (widest + 2.0 * DIALOG_PAD * s).max(DIALOG_MIN_W * s);
    let row = Node::row()
        .gap(GAP * s)
        .height(BUTTON_H * s)
        .child(Node::row().grow(1.0))
        .children(buttons.iter().enumerate().map(|(i, l)| button_at(i, l)));
    Node::column()
        .width(width)
        .pad(DIALOG_PAD * s)
        .gap(GAP * s)
        .fill(c.raised, RADIUS * 1.5 * s)
        .border(s, c.line)
        .child(Node::text(title, Weight::Medium, TITLE_PX * s, c.text))
        .children(
            body.iter()
                .map(|l| Node::text(*l, Weight::Regular, LABEL_PX * s, c.muted)),
        )
        .child(row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Chrome, Frame, Item, Rect, Theme, compose};

    fn laid(root: &Node, font: &UiText) -> Frame {
        compose(
            root,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 500.0,
                h: 400.0,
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

    fn column_of(n: Node) -> Node {
        Node::row().child(n).child(Node::row().grow(1.0))
    }

    #[test]
    fn menu_items_are_targets_but_rules_and_disabled_items_are_not() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let entries = [
            Entry::item("Open").hint("Ctrl+O"),
            Entry::Rule,
            Entry::item("Save").enabled(false),
            Entry::item("Quit"),
        ];
        let f = laid(&column_of(menu(skin, &font, 10, &entries, Some(0))), &font);
        assert_eq!(
            f.focus,
            vec![10, 13],
            "ids follow entry index, skipping rules and disabled"
        );
        let lit = laid(&column_of(menu(skin, &font, 10, &entries, Some(3))), &font);
        assert_ne!(f.scene, lit.scene, "the lit entry changes the paint");
        assert_eq!(f.hits, lit.hits);
    }

    #[test]
    fn a_menu_is_as_wide_as_its_widest_entry_and_grows_with_the_hint() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let width = |e: &[Entry]| {
            laid(&column_of(menu(skin, &font, 1, e, None)), &font).hits[0]
                .rect
                .w
        };
        let plain = width(&[Entry::item("Open")]);
        let hinted = width(&[Entry::item("Open").hint("Ctrl+Shift+O")]);
        assert!(hinted > plain + 40.0);
    }

    #[test]
    fn menu_text_sits_on_the_centred_baseline_of_its_row() {
        let (c, font) = setup();
        for s in [1.0, 2.0] {
            let entry = [Entry::item("Open").hint("Ctrl+O")];
            let f = laid(
                &column_of(menu(Skin::new(&c, s), &font, 1, &entry, None)),
                &font,
            );
            let row = f.hits[0].rect;
            let runs: Vec<_> = f
                .scene
                .items
                .iter()
                .filter_map(|i| match i {
                    Item::Text(t) => Some(t),
                    _ => None,
                })
                .collect();
            assert_eq!(runs.len(), 2, "label and hint");
            for t in runs {
                let centred = row.y + row.h / 2.0 + font.centre_drop(LABEL_PX * s);
                assert!((t.baseline - centred).abs() < 0.01, "{} at {s}x", t.text);
            }
        }
    }

    #[test]
    fn an_overflowing_menu_id_gets_no_target() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let e = [Entry::item("a"), Entry::item("b"), Entry::item("c")];
        let f = laid(&column_of(menu(skin, &font, Id::MAX - 1, &e, None)), &font);
        assert_eq!(f.focus, vec![Id::MAX - 1, Id::MAX]);
    }

    #[test]
    fn a_dialog_numbers_its_buttons_and_primary_changes_the_paint() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let make = |p| {
            laid(
                &column_of(dialog(
                    skin,
                    &font,
                    20,
                    "Discard?",
                    &["Unsaved edits."],
                    &["Cancel", "Discard"],
                    p,
                )),
                &font,
            )
        };
        let (a, b, none) = (make(0), make(1), make(9));
        assert_eq!(a.focus, vec![20, 21]);
        assert_ne!(a.scene, b.scene);
        assert_ne!(a.scene, none.scene);
        let hit = |id| {
            a.hits
                .iter()
                .find(|h| h.id == id)
                .map(|h| h.rect)
                .expect("button")
        };
        let (cancel, discard) = (hit(20), hit(21));
        assert!(cancel.x + cancel.w <= discard.x, "buttons keep their order");
        assert!(discard.x > 150.0, "buttons are right-aligned");
        assert_eq!(a.hit_test(discard.x + 2.0, discard.y + 2.0), Some(21));
    }

    #[test]
    fn a_dialog_grows_to_fit_long_content_and_keeps_every_target_inside() {
        let (c, font) = setup();
        let long = "A deliberately long title that is wider than the minimum panel";
        let labels = [
            "Save all changes",
            "Discard everything",
            "Cancel",
            "Ask me later",
            "Help",
        ];
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: 2000.0,
            h: 400.0,
        };
        // A marker box after the dialog starts exactly at the panel's right edge.
        let edge = |d: Node| {
            let f = compose(
                &Node::row().child(d).child(Node::custom(99).grow(1.0)),
                whole,
                &font,
            );
            let at = f
                .hits
                .iter()
                .find(|h| h.id == 99)
                .map(|h| h.rect.x)
                .expect("marker");
            (f, at)
        };
        for scale in [1.0, 2.0] {
            let skin = Skin::new(&c, scale);
            let (short, min_edge) = edge(dialog(skin, &font, 1, "T", &[], &["OK"], 0));
            assert_eq!(short.focus, vec![1, 99]);
            assert!(
                (min_edge - 360.0 * scale).abs() < 0.5,
                "short content keeps the minimum"
            );
            let (f, panel) = edge(dialog(skin, &font, 1, long, &[long], &labels, 0));
            assert!(panel > 360.0 * scale, "long content widens the panel");
            assert_eq!(
                f.focus.len(),
                labels.len() + 1,
                "the buttons and the marker"
            );
            for h in f.hits.iter().filter(|h| h.id != 99) {
                assert!(
                    h.rect.x >= 0.0 && h.rect.x + h.rect.w <= panel + 0.5,
                    "target {} escapes",
                    h.id
                );
            }
        }
    }

    #[test]
    fn a_button_is_one_target_sized_by_its_label() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let w = |l: &str| {
            laid(&column_of(button(skin, &font, 5, l, true)), &font).hits[0]
                .rect
                .w
        };
        assert!(w("Apply changes") > w("OK") + 30.0);
    }
}
