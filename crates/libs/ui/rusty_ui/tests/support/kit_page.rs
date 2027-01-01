//! One page with every widget of the kit, built only from `rusty_ui`. The
//! `kit_page` test composes it at 1x and 2x; the host's `kit` example draws it
//! in a window (card #1865: a second call site for each widget).

use rusty_render::{Chrome, Id, Node, Rect, UiText};
use rusty_ui::{
    Axis, Entry, FormItem, Row, Side, Skin, Split, button, checkbox, dialog, form_section, layer,
    menu, place, select, select_menu, split, tabs, tooltip, tree, windowed,
};

/// Ids by widget, so a test can name what it looks for.
pub const TABS: Id = 10;
pub const CHECK: Id = 20;
pub const SELECT: Id = 30;
pub const SPLIT: Id = 50;
pub const TREE: Id = 100;
pub const LIST: Id = 60;
pub const SCRIM: Id = 70;
pub const PANEL: Id = 71;
pub const DIALOG: Id = 200;
pub const SAVE: Id = 90;

pub const WINDOW: (f32, f32) = (720.0, 480.0);
const ROWS: usize = 200;
/// The list's row height and viewport (logical px).
pub const ROW_H: f32 = 24.0;
pub const VIEW_H: f32 = 160.0;
pub const LIST_ROWS: usize = ROWS;

/// What the page shows.
#[derive(Clone, Copy)]
pub struct State {
    pub select_open: bool,
    pub scroll: f32,
}

/// The page in a `WINDOW`-sized box (logical px, scaled by `scale`).
pub fn kit_page(chrome: &Chrome, font: &UiText, scale: f32, state: State) -> Node {
    let skin = Skin::new(chrome, scale);
    let s = scale;
    let (w, h) = (WINDOW.0 * s, WINDOW.1 * s);
    let pane = |n: f32| (n * s).floor();
    let rows = [
        Row {
            label: "src",
            depth: 0,
            open: Some(true),
        },
        Row {
            label: "lib.rs",
            depth: 1,
            open: None,
        },
        Row {
            label: "tests",
            depth: 0,
            open: Some(false),
        },
    ];
    let list = windowed(LIST, ROWS, ROW_H * s, VIEW_H * s, state.scroll, |i| {
        // The height `windowed` counts on, or rows drift off its stride.
        Node::text(
            format!("Row {i}"),
            rusty_render::Weight::Regular,
            13.0 * s,
            chrome.text,
        )
        .height(ROW_H * s)
    });
    let form = form_section(
        skin,
        font,
        pane(320.0),
        "Settings",
        [
            FormItem {
                label: "Theme",
                hint: Some("Applies to every window"),
                control: select(skin, font, SELECT, 120.0 * s, "Dark", state.select_open),
                control_w: 120.0 * s,
            },
            FormItem {
                label: "A label long enough that it has to be cut with an ellipsis",
                hint: None,
                control: checkbox(skin, font, CHECK, "On", true),
                control_w: 80.0 * s,
            },
        ],
    );
    let body = split(
        skin,
        SPLIT,
        Split {
            axis: Axis::Across,
            total: w - 32.0 * s,
            cross: 200.0 * s,
            pos: 220.0 * s,
            active: false,
        },
        tree(skin, TREE, &rows, Some(1)),
        list,
    );
    Node::column()
        .fill(chrome.base, 0.0)
        .pad(16.0 * s)
        .gap(12.0 * s)
        .height(h)
        .child(tabs(skin, font, TABS, &["Files", "Search", "Settings"], 2))
        .child(form)
        .child(body)
        .child(button(skin, font, SAVE, "Save", true))
}

/// The open select's options under its trigger, as a layer over the page.
pub fn select_layer(chrome: &Chrome, font: &UiText, scale: f32, anchor: Rect) -> Node {
    let skin = Skin::new(chrome, scale);
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        w: WINDOW.0 * scale,
        h: WINDOW.1 * scale,
    };
    let menu = select_menu(skin, font, 300, &["Dark", "Light", "System"], Some(0));
    let at = place(
        anchor,
        (120.0 * scale, 96.0 * scale),
        bounds,
        Side::Below,
        2.0 * scale,
    );
    layer((bounds.w, bounds.h), at, SCRIM, PANEL, menu)
}

/// A confirm dialog centred as a layer, with a tip beside it.
pub fn dialog_layer(chrome: &Chrome, font: &UiText, scale: f32) -> Node {
    let skin = Skin::new(chrome, scale);
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        w: WINDOW.0 * scale,
        h: WINDOW.1 * scale,
    };
    let body = Node::column()
        .gap(8.0 * scale)
        .child(dialog(
            skin,
            font,
            DIALOG,
            "Discard changes?",
            &["This cannot be undone."],
            &["Cancel", "Discard"],
            1,
        ))
        .child(tooltip(
            skin,
            font,
            "Changes are kept until you close the window",
            240.0 * scale,
        ))
        .child(menu(
            skin,
            font,
            400,
            &[
                Entry::Item {
                    label: "Copy",
                    hint: "Ctrl+C",
                    enabled: true,
                },
                Entry::Rule,
            ],
            None,
        ));
    let at = place(
        Rect {
            x: bounds.w / 2.0,
            y: bounds.h / 2.0,
            w: 0.0,
            h: 0.0,
        },
        (360.0 * scale, 260.0 * scale),
        bounds,
        Side::Below,
        0.0,
    );
    layer((bounds.w, bounds.h), at, SCRIM, PANEL, body)
}
