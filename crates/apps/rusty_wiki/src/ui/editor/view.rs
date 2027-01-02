//! The editor window drawn from its state. No windowing, no I/O.

use rusty_render::{Chrome, Id, Node, UiText, Weight};
use rusty_ui::{button, dialog, windowed, Skin, TextArea};
use rusty_vmd::DocPath;

/// What each target asks for.
pub const SAVE: Id = 1;
pub const RELOAD: Id = 2;
pub const LIST: Id = 3;
pub const EDITOR: Id = 4;
pub const PREVIEW: Id = 5;
/// The unsaved-changes buttons, in this order from here.
pub const ANSWER_SAVE: Id = 10;
pub const ANSWER_DISCARD: Id = 11;
pub const ANSWER_CANCEL: Id = 12;
/// Page `i` of the list is `FIRST_PAGE + i`.
pub const FIRST_PAGE: Id = 1000;

const TEXT: f32 = 14.0;
const SIDE: f32 = 220.0;
const ROW_H: f32 = 28.0;
const BAR_H: f32 = 44.0;
const STATUS_H: f32 = 26.0;
const PAD: f32 = 8.0;
/// From the top of a bar to the top of its text.
const DROP: f32 = 12.0;

/// Everything the window shows.
pub struct Model<'a> {
    pub pages: &'a [DocPath],
    pub open: Option<&'a DocPath>,
    pub area: &'a TextArea,
    pub preview: &'a mut super::super::rich::Preview,
    pub preview_size: (f32, f32),
    pub editing: bool,
    pub dirty: bool,
    pub notice: &'a str,
    /// How far the page list is scrolled.
    pub scrolled: f32,
}

/// The height of the page list in a window `height` px tall.
pub fn list_height(height: f32, scale: f32) -> f32 {
    height.max(0.0) - 2.0 * PAD * scale
}

/// The editor box, as width and height, in a window of `size`.
pub fn area_size(size: (f32, f32), scale: f32) -> (f32, f32) {
    let width = size.0 - (SIDE + 2.0 * PAD) * scale;
    let height = size.1 - (BAR_H + STATUS_H + 2.0 * PAD) * scale;
    (width.max(0.0), height.max(0.0))
}

/// Keep the full source width when two readable panes won't fit.
pub fn preview_width(room: f32, scale: f32) -> f32 {
    if room >= 560.0 * scale {
        room / 2.0
    } else {
        0.0
    }
}

/// The type size of the editor.
pub fn text_px(scale: f32) -> f32 {
    TEXT * scale
}

/// The height of the list of `len` pages past what shows.
pub fn list_limit(len: usize, height: f32, scale: f32) -> f32 {
    rusty_ui::max_offset(len, ROW_H * scale, list_height(height, scale))
}

fn line(skin: Skin, text: &str, color: u32) -> Node {
    let text = Node::text(text, Weight::Regular, skin.px(TEXT), color);
    Node::column()
        .child(Node::row().height(skin.px(DROP) / 2.0))
        .child(text.height(skin.px(ROW_H) - skin.px(DROP) / 2.0))
}

fn page_list(model: &Model, skin: Skin, font: &UiText, height: f32) -> Node {
    let row = |i: usize| {
        let path = &model.pages[i];
        let on = model.open == Some(path);
        let room = skin.px(SIDE - 3.0 * PAD);
        let label = font.fit_tail(path.as_str(), Weight::Regular, skin.px(TEXT), room);
        let mut row = Node::row()
            .height(skin.px(ROW_H))
            .child(Node::row().width(skin.px(PAD)))
            .child(line(skin, &label, skin.chrome.text));
        if on {
            row = row.fill(skin.chrome.press, skin.px(4.0));
        }
        match Id::try_from(i).ok().and_then(|i| FIRST_PAGE.checked_add(i)) {
            Some(id) => row.id(id).focusable(),
            None => row,
        }
    };
    let list = windowed(
        LIST,
        model.pages.len(),
        skin.px(ROW_H),
        list_height(height, skin.scale),
        model.scrolled,
        row,
    );
    Node::column()
        .width(skin.px(SIDE))
        .pad(skin.px(PAD))
        .fill(skin.chrome.sunk, 0.0)
        .child(list)
}

fn bar(model: &Model, skin: Skin, font: &UiText) -> Node {
    let mut name = model.open.map_or("No page", |p| p.as_str()).to_owned();
    if model.dirty {
        name.push_str("  (unsaved)");
    }
    let actions = model.open.map(|_| {
        Node::row()
            .gap(skin.px(PAD))
            .child(button(skin, font, RELOAD, "Reload", false))
            .child(button(skin, font, SAVE, "Save", model.dirty))
    });
    Node::row()
        .height(skin.px(BAR_H))
        .pad(skin.px(PAD))
        .child(line(skin, &name, skin.chrome.text).grow(1.0))
        .children(actions)
}

/// The window while a page is being edited.
pub fn view(model: Model, chrome: &Chrome, font: &UiText, scale: f32, height: f32) -> Node {
    let skin = Skin::new(chrome, scale);
    let body = match model.open {
        Some(_) => {
            let source = model.area.node(skin, EDITOR, model.editing, font);
            let (width, height) = model.preview_size;
            if width > 0.0 {
                let pane = model
                    .preview
                    .node(skin, font, PREVIEW, width - skin.px(PAD), height);
                Node::row().gap(skin.px(PAD)).child(source).child(pane)
            } else {
                source
            }
        }
        None => line(skin, "This store has no pages.", chrome.muted),
    };
    let page = Node::column()
        .grow(1.0)
        .child(bar(&model, skin, font))
        .child(Node::column().grow(1.0).pad(skin.px(PAD)).child(body))
        .child(
            Node::row()
                .height(skin.px(STATUS_H))
                .child(Node::row().width(skin.px(PAD)))
                .child(line(skin, model.notice, chrome.muted)),
        );
    Node::row()
        .fill(chrome.base, 0.0)
        .child(page_list(&model, skin, font, height))
        .child(page)
}

/// The question asked before unsaved text would be lost. It is the whole
/// window, so nothing behind it can be clicked or tabbed to.
pub fn question(chrome: &Chrome, font: &UiText, scale: f32, name: &str) -> Node {
    let skin = Skin::new(chrome, scale);
    let body = format!("{name} has changes that are not saved.");
    let panel = dialog(
        skin,
        font,
        ANSWER_SAVE,
        "Unsaved changes",
        &[&body],
        &["Save", "Discard", "Cancel"],
        0,
    );
    let grow = || Node::column().grow(1.0);
    Node::column()
        .fill(chrome.base, 0.0)
        .child(grow())
        .child(Node::row().child(grow()).child(panel).child(grow()))
        .child(grow())
}
