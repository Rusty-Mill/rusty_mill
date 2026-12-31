//! The window drawn from its state. No windowing, no I/O.

use std::path::Path;

use rusty_render::{Chrome, Id, Node, UiText, Weight};
use rusty_ui::{button, checkbox, Skin};

use super::settings::Settings;

/// What each target asks for.
pub const DRIVE: Id = 1;
pub const PASTE: Id = 2;
pub const CLEAR_PROJECT: Id = 3;
pub const CLEAR_PROGRAM: Id = 4;
pub const WRITE: Id = 5;
pub const REPLAY: Id = 6;
pub const MOUNT: Id = 7;
pub const ACKNOWLEDGE: Id = 8;

/// Where the mount stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum State {
    Idle,
    Starting,
    Mounted,
    Stopping,
}

/// Everything the window shows.
pub struct Model<'a> {
    pub settings: &'a Settings,
    pub state: State,
    pub notice: &'a str,
    pub log: &'a [String],
    /// The drive of a mount not confirmed unmounted.
    pub unresolved: Option<&'a str>,
}

const TEXT: f32 = 14.0;
const TITLE: f32 = 20.0;
const LABEL_W: f32 = 120.0;
const ROW_H: f32 = 32.0;
const LINE_H: f32 = 20.0;
const PAD: f32 = 16.0;
/// From the top of a button to the top of its text.
const DROP: f32 = 4.0;
/// The most characters of a path or log line that are shown.
const SHOWN: usize = 72;

/// The end of `text`, which for a path is the part that tells it apart.
fn tail(text: &str) -> String {
    let over = text.chars().count().saturating_sub(SHOWN);
    match over {
        0 => text.to_owned(),
        _ => format!("…{}", text.chars().skip(over + 1).collect::<String>()),
    }
}

fn named(path: Option<&Path>, hint: &str) -> String {
    path.map_or_else(|| hint.to_owned(), |p| tail(&p.to_string_lossy()))
}

struct Draw<'a> {
    skin: Skin<'a>,
    font: &'a UiText,
}

impl Draw<'_> {
    fn text(&self, text: impl Into<String>, color: u32) -> Node {
        Node::text(text, Weight::Regular, self.skin.px(TEXT), color).height(self.skin.px(LINE_H))
    }

    /// `node`, lowered to sit level with the text of a button beside it.
    fn level(&self, node: Node) -> Node {
        Node::column()
            .child(Node::row().height(self.skin.px(DROP)))
            .child(node)
    }

    fn row(&self, label: &str, value: String, controls: Vec<Node>) -> Node {
        let muted = self.skin.chrome.muted;
        Node::row()
            .height(self.skin.px(ROW_H))
            .gap(self.skin.px(8.0))
            .child(
                self.level(self.text(label, muted))
                    .width(self.skin.px(LABEL_W)),
            )
            .children(controls)
            .child(
                self.level(self.text(value, self.skin.chrome.text))
                    .grow(1.0),
            )
    }

    /// A button, which is only a target while `live`.
    fn button(&self, id: Id, label: &str, primary: bool, live: bool) -> Node {
        match live {
            true => button(self.skin, self.font, id, label, primary),
            false => {
                let width = self.font.width(label, Weight::Regular, self.skin.px(TEXT));
                self.level(self.text(label, self.skin.chrome.muted))
                    .width(width + self.skin.px(24.0))
            }
        }
    }

    fn check(&self, id: Id, label: &str, on: bool, live: bool) -> Node {
        match live {
            true => checkbox(self.skin, self.font, id, label, on),
            false => {
                let mark = if on { "on" } else { "off" };
                self.text(format!("{label}: {mark}"), self.skin.chrome.muted)
            }
        }
    }
}

pub fn view(model: &Model, chrome: &Chrome, font: &UiText, scale: f32, size: (f32, f32)) -> Node {
    let draw = Draw {
        skin: Skin::new(chrome, scale),
        font,
    };
    let px = |v: f32| v * scale;
    let settings = model.settings;
    let idle = model.state == State::Idle;
    let (label, live) = match model.state {
        State::Idle => (
            "Mount",
            settings.mount_args().is_ok() && model.unresolved.is_none(),
        ),
        State::Starting => ("Stop", true),
        State::Mounted => ("Unmount", true),
        State::Stopping => ("Unmounting…", false),
    };
    let project = match settings.project.as_str() {
        "" => "none: copy a project name, then Paste".to_owned(),
        name => tail(name),
    };
    let store = named(settings.store.as_deref(), "drop a .db file on this window");
    let program = named(
        settings.program.as_deref(),
        "drop wiki-adr.cmd on this window",
    );
    let mut page = Node::column()
        .fill(chrome.base, 0.0)
        .pad(px(PAD))
        .gap(px(8.0))
        .child(Node::text("rusty_wiki", Weight::Medium, px(TITLE), chrome.text).height(px(28.0)))
        .child(draw.row("Store", store, vec![]))
        .child(draw.row(
            "Drive",
            String::new(),
            vec![draw.button(DRIVE, &format!("{}:", settings.drive), false, idle)],
        ))
        .child(draw.row(
            "ADR project",
            project,
            vec![
                draw.button(PASTE, "Paste", false, idle),
                draw.button(CLEAR_PROJECT, "Clear", false, idle),
            ],
        ))
        .child(draw.row(
            "Fetch program",
            program,
            vec![draw.button(CLEAR_PROGRAM, "Clear", false, idle)],
        ))
        .child(draw.check(WRITE, "Allow editing", settings.write, idle));
    if settings.write {
        let label = "Save drafts left by an earlier mount";
        page = page.child(draw.check(REPLAY, label, settings.replay, idle));
    }
    page = page.child(
        Node::row()
            .height(px(ROW_H))
            .gap(px(12.0))
            .child(draw.button(MOUNT, label, true, live))
            .child(draw.level(draw.text(model.notice, chrome.text)).grow(1.0)),
    );
    let mut rows = if settings.write { 9.0 } else { 8.0 };
    if let Some(drive) = model.unresolved.filter(|_| idle) {
        rows += 1.0;
        let said = format!("A mount on {drive}: was not confirmed unmounted");
        page = page.child(
            Node::row()
                .height(px(ROW_H))
                .gap(px(12.0))
                .child(draw.button(ACKNOWLEDGE, "I checked: not mounted", false, true))
                .child(draw.level(draw.text(said, chrome.text)).grow(1.0)),
        );
    }
    // The newest lines that fit under the controls.
    let used = rows * (ROW_H + 8.0) + 2.0 * PAD;
    let room = ((size.1 / scale - used) / LINE_H).max(3.0) as usize;
    let from = model.log.len().saturating_sub(room);
    page.children(
        model.log[from..]
            .iter()
            .map(|line| draw.text(tail(line), chrome.muted)),
    )
}
