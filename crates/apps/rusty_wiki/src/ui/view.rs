//! The window drawn from its state. No windowing, no I/O.

use std::path::Path;

use rusty_render::{Chrome, Id, Node, Rect, UiText, Weight};
use rusty_ui::{button, checkbox, layer_scroll, place, select, select_menu, Side, Skin};

use super::settings::{Settings, LETTERS};

/// What each target asks for.
pub const DRIVE: Id = 1;
pub const PASTE: Id = 2;
pub const CLEAR_PROJECT: Id = 3;
pub const CLEAR_PROGRAM: Id = 4;
pub const WRITE: Id = 5;
pub const REPLAY: Id = 6;
pub const MOUNT: Id = 7;
pub const ACKNOWLEDGE: Id = 8;
/// The drive menu, open over the window: a click outside it, the box it
/// scrolls in, and option `i` of `LETTERS` at `DRIVE_FIRST + i`.
pub const DRIVE_SCRIM: Id = 9;
pub const DRIVE_SCROLL: Id = 10;
pub const DRIVE_FIRST: Id = 20;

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
    /// The drive menu is open, scrolled this far (px).
    pub drive_menu: Option<f32>,
    /// The id the drive select answers to (`held`).
    pub drive_id: Id,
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
/// The drive select's width; the menu opens under it.
const DRIVE_W: f32 = 72.0;
/// Where a drive menu row and its frame sit, as the kit draws them (logical
/// px): the menu's height for room to open in, not a layout input.
const MENU_ROW: f32 = 26.0;
const MENU_EDGE: f32 = 4.0;

/// The id the drive select answers to while it holds the focus. Choosing an
/// option leaves the shell's focus on that option's id, which the closed page
/// lacks; the select takes it over so Enter and Tab carry on from the select.
pub fn held(focus: Option<Id>) -> Id {
    let options = DRIVE_FIRST..DRIVE_FIRST + LETTERS.len() as Id;
    focus.filter(|id| options.contains(id)).unwrap_or(DRIVE)
}

/// The drive menu's options: `D:` through `Z:`, the current one lit.
pub fn drive_menu(chrome: &Chrome, font: &UiText, scale: f32, current: char, held: Id) -> Node {
    let names: Vec<String> = LETTERS.iter().map(|c| format!("{c}:")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let lit = LETTERS.iter().position(|c| *c == current);
    let menu = select_menu(Skin::new(chrome, scale), font, DRIVE_FIRST, &names, lit);
    // The shell keeps the focus on what had it (`held`), and routes
    // a key only to a focus that is in the frame. This unseen, zero-size stand-in
    // keeps it there, so Escape still reaches the menu. An option that holds
    // the focus is in the menu already; a second node with its id would
    // make Tab stall on the first.
    match held == DRIVE {
        true => Node::stack().child(menu).child(stand_in()),
        false => menu,
    }
}

fn stand_in() -> Node {
    Node::row().id(DRIVE).focusable().width(0.0).height(0.0)
}

/// The box the drive menu opens in, under its select: as tall as the menu,
/// or as the window leaves, and beyond that it scrolls (`size` is the window
/// in px).
pub fn drive_box(scale: f32, size: (f32, f32)) -> Rect {
    let px = |v: f32| v * scale;
    let anchor = Rect {
        x: px(PAD + LABEL_W + 8.0),
        y: px(PAD + 28.0 + 8.0 + ROW_H + 8.0),
        w: px(DRIVE_W),
        h: px(ROW_H),
    };
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        w: size.0,
        h: size.1,
    };
    let below = size.1 - (anchor.y + anchor.h) - px(2.0) - px(PAD);
    let natural = px(LETTERS.len() as f32 * MENU_ROW + 2.0 * MENU_EDGE);
    place(
        anchor,
        (anchor.w, natural.min(below)),
        bounds,
        Side::Below,
        px(2.0),
    )
}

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

    /// The drive select, which is only a target while `idle`.
    fn drive(&self, id: Id, drive: char, idle: bool, open: bool) -> Node {
        let label = format!("{drive}:");
        match idle {
            true => select(
                self.skin,
                self.font,
                id,
                self.skin.px(DRIVE_W),
                &label,
                open,
            ),
            false => self.button(id, &label, false, false),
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
    // An open menu is composed alone, so input reaches only it (the shell
    // routes the whole frame); the window is not drawn under it.
    if let Some(scroll) = model.drive_menu.filter(|_| idle) {
        let menu = drive_menu(chrome, font, scale, settings.drive, model.drive_id);
        let at = drive_box(scale, size);
        let scrolled = (DRIVE_SCROLL, scroll);
        return layer_scroll(size, at, DRIVE_SCRIM, scrolled, menu);
    }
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
            vec![draw.drive(
                model.drive_id,
                settings.drive,
                idle,
                model.drive_menu.is_some(),
            )],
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

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{compose, Frame, Theme};
    use rusty_ui::{reachable, Focus, Input, Key, Route};

    const WINDOW: (f32, f32) = (760.0, 520.0);

    fn frame(scale: f32, open: Option<f32>) -> Frame {
        let chrome = Chrome::from_theme(&Theme::default());
        let font = UiText::embedded().expect("fonts");
        let settings = Settings::default();
        let model = Model {
            settings: &settings,
            state: State::Idle,
            notice: "",
            log: &[],
            unresolved: None,
            drive_menu: open,
            drive_id: DRIVE,
        };
        let size = (WINDOW.0 * scale, WINDOW.1 * scale);
        let root = Node::column().child(view(&model, &chrome, &font, scale, size));
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            w: size.0,
            h: size.1,
        };
        compose(&root, bounds, &font)
    }

    #[test]
    fn the_drive_select_is_a_target_in_the_window_until_the_menu_opens() {
        for scale in [1.0, 2.0] {
            let page = frame(scale, None);
            assert!(page.focus.contains(&DRIVE), "{scale}x");
            assert!(page.focus.contains(&WRITE), "{scale}x");
            let at = page
                .hits
                .iter()
                .find(|h| h.id == DRIVE)
                .expect("select")
                .rect;
            assert!(at.h > 0.0 && at.x + at.w <= WINDOW.0 * scale, "{scale}x");
        }
    }

    #[test]
    fn an_open_menu_takes_all_the_input_and_nothing_of_the_window_is_reachable() {
        for scale in [1.0, 2.0] {
            let open = reachable(frame(scale, Some(0.0)));
            assert!(!open.focus.is_empty(), "{scale}x");
            let page = [DRIVE, PASTE, WRITE, MOUNT, CLEAR_PROJECT];
            assert!(open.focus.iter().all(|id| !page.contains(id)), "{scale}x");
            let options = DRIVE_FIRST..DRIVE_FIRST + LETTERS.len() as Id;
            assert!(open.focus.iter().all(|id| options.contains(id)), "{scale}x");
            assert!(open.hits.iter().any(|h| h.id == DRIVE_SCRIM), "{scale}x");
            let scroll = open.hits.iter().find(|h| h.id == DRIVE_SCROLL);
            let at = scroll.expect("scroll box").rect;
            let (w, h) = (WINDOW.0 * scale, WINDOW.1 * scale);
            assert!(at.x >= 0.0 && at.y >= 0.0 && at.x + at.w <= w && at.y + at.h <= h);
        }
    }

    #[test]
    fn the_menu_is_taller_than_its_box_so_it_scrolls_and_tab_stays_in_it() {
        let shown = reachable(frame(1.0, Some(0.0))).focus.len();
        assert!(
            shown > 5 && shown < LETTERS.len(),
            "{shown} of {}",
            LETTERS.len()
        );
        let (chrome, font) = (
            Chrome::from_theme(&Theme::default()),
            UiText::embedded().expect("fonts"),
        );
        let (menu, at) = (
            drive_menu(&chrome, &font, 1.0, 'X', DRIVE),
            drive_box(1.0, WINDOW),
        );
        let end = rusty_ui::settle(&menu, &font, at.w, at.h, 1.0e6, None);
        assert!(end > 0.0, "the menu outgrows its box");
        let far = reachable(frame(1.0, Some(end)));
        assert!(far.focus.contains(&(DRIVE_FIRST + LETTERS.len() as Id - 1)));
        assert!(!far.focus.contains(&DRIVE_FIRST));
        let mut focus = Focus::default();
        let first = reachable(frame(1.0, Some(0.0)));
        for _ in 0..=shown {
            first.route(&mut focus, Input::Key(Key::Next));
        }
        let owner = focus.owner().expect("focused");
        assert!(
            first.focus.contains(&owner),
            "Tab wraps inside the visible options"
        );
    }

    #[test]
    fn escape_reaches_the_menu_from_the_select_that_opened_it_and_tab_reaches_every_option() {
        let open = frame(1.0, Some(0.0));
        let mut focus = Focus::default();
        focus.set(DRIVE);
        let msg = open
            .route(&mut focus, Input::Key(Key::Escape))
            .expect("routed");
        assert_eq!(msg.act, rusty_ui::Act::Key(Key::Escape));
        // Unfiltered, as the shell composes it while the menu reveals focus.
        let last = DRIVE_FIRST + LETTERS.len() as Id - 1;
        assert!(
            open.focus.contains(&last),
            "a clipped option stays tabbable"
        );
    }

    #[test]
    fn a_closed_page_answers_to_the_option_that_held_the_focus() {
        let option = DRIVE_FIRST + 5;
        let chrome = Chrome::from_theme(&Theme::default());
        let font = UiText::embedded().expect("fonts");
        let settings = Settings::default();
        let model = Model {
            settings: &settings,
            state: State::Idle,
            notice: "",
            log: &[],
            unresolved: None,
            drive_menu: None,
            drive_id: held(Some(option)),
        };
        let root = view(&model, &chrome, &font, 1.0, WINDOW);
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            w: WINDOW.0,
            h: WINDOW.1,
        };
        let page = compose(&root, bounds, &font);
        assert!(page.focus.contains(&option) && !page.focus.contains(&DRIVE));
        let mut focus = Focus::default();
        focus.set(option);
        let msg = page
            .route(&mut focus, Input::Key(Key::Activate))
            .expect("Enter routes");
        assert_eq!(msg.id, option);
    }

    #[test]
    fn an_option_holding_the_focus_is_not_doubled_in_the_open_menu() {
        let chrome = Chrome::from_theme(&Theme::default());
        let font = UiText::embedded().expect("fonts");
        let option = DRIVE_FIRST + 4;
        for held in [DRIVE, option] {
            let menu = drive_menu(&chrome, &font, 1.0, 'X', held);
            let area = Rect {
                x: 0.0,
                y: 0.0,
                w: 200.0,
                h: 900.0,
            };
            let ids = compose(&menu, area, &font).focus;
            let count = |id| ids.iter().filter(|i| **i == id).count();
            assert_eq!(count(option), 1, "held {held}");
            assert_eq!(count(DRIVE), usize::from(held == DRIVE), "held {held}");
        }
    }
}
