//! The editor window itself: state and what keys and presses do to it.

use std::path::Path;
use std::sync::Arc;

use rusty_render::{Chrome, Frame, Hit, Id, Node, Theme, UiText};
use rusty_render_host::clipboard::Clipboard;
use rusty_render_host::cpu::CpuPresenter;
use rusty_render_host::shell::{self, App, Config, Cx};
use rusty_render_host::{EditKey, Mods, Typed};
use rusty_ui::{Act, Motion, Msg, TextArea};
use rusty_vmd::{DocPath, DocStore, Error};
use rusty_vmd_sqlite::SqliteStore;
use winit::window::Window;

use super::super::rich;
use super::pages::Pages;
use super::view::{self, Model};
use crate::transfer::now;

/// What waits on the answer about unsaved changes.
#[derive(Debug, Clone, PartialEq)]
enum Pending {
    Close,
    Open(DocPath),
}

/// Text targets at and above this are editor pages, one per opening, so that
/// what was being composed in one page never lands in the next.
const FIRST_TARGET: Id = 2000;
/// The text target while no page takes text: the host sends typed keys only to
/// a target, and the window's shortcuts and Escape have to arrive.
const WINDOW_TARGET: Id = 1999;

struct Editor<S> {
    pages: Pages<S>,
    area: TextArea,
    preview: rich::Preview,
    /// Keys go to the text. Escape turns it off, so Tab reaches the rest.
    editing: bool,
    pending: Option<Pending>,
    /// The window should close now; nothing is left to ask.
    quit: bool,
    opened: Id,
    scrolled: f32,
    notice: String,
    /// The targets of the frame last shown, for where a press landed.
    hits: Vec<Hit>,
    size: (f32, f32),
    scale: f32,
    chrome: Chrome,
    font: UiText,
    presenter: Option<CpuPresenter>,
}

impl<S: DocStore> Editor<S> {
    fn new(pages: Pages<S>, font: UiText) -> Self {
        let mut editor = Self {
            area: TextArea::new(""),
            preview: rich::Preview::default(),
            editing: false,
            pending: None,
            quit: false,
            opened: 0,
            scrolled: 0.0,
            notice: String::new(),
            hits: Vec::new(),
            size: (0.0, 0.0),
            scale: 1.0,
            chrome: Chrome::from_theme(&Theme::default()),
            font,
            presenter: None,
            pages,
        };
        if let Some(first) = editor.pages.paths().first().cloned() {
            editor.open(&first);
        }
        editor
    }

    fn dirty(&self) -> bool {
        self.pages.dirty(self.area.buffer().text())
    }

    fn open(&mut self, path: &DocPath) {
        match self.pages.load(path) {
            Ok(body) => {
                self.area = TextArea::new(&body);
                self.preview = rich::Preview::default();
                self.preview.update(&body);
                self.editing = true;
                self.opened = self.opened.wrapping_add(1);
                self.notice.clear();
            }
            Err(e) => self.notice = format!("Could not open {path}: {e}"),
        }
    }

    /// True when nothing is left unsaved.
    fn save(&mut self) -> bool {
        if !self.dirty() {
            self.notice = "Nothing to save".to_owned();
            return true;
        }
        match self.pages.save(self.area.buffer().text(), now()) {
            Ok(()) => {
                self.notice = "Saved".to_owned();
                true
            }
            Err(Error::Conflict { .. }) => {
                self.notice = "Not saved: this page was changed elsewhere. Your text is \
                               still here; copy it before you reload."
                    .to_owned();
                false
            }
            Err(e) => {
                self.notice = format!("Not saved: {e}");
                false
            }
        }
    }

    /// Does `wanted` now, or asks first when that would lose text.
    fn request(&mut self, wanted: Pending) {
        match self.dirty() {
            true => self.pending = Some(wanted),
            false => self.carry_out(wanted),
        }
    }

    fn carry_out(&mut self, wanted: Pending) {
        match wanted {
            Pending::Close => self.quit = true,
            Pending::Open(path) => self.open(&path),
        }
    }

    /// The operating system asks to close: true to let it.
    fn may_close(&mut self) -> bool {
        if !self.dirty() {
            return true;
        }
        self.pending = Some(Pending::Close);
        false
    }

    fn answer(&mut self, id: Id) {
        let Some(wanted) = self.pending.clone() else {
            return;
        };
        match id {
            view::ANSWER_SAVE => {
                self.pending = None;
                if self.save() {
                    self.carry_out(wanted);
                }
            }
            view::ANSWER_DISCARD => {
                self.pending = None;
                self.carry_out(wanted);
            }
            view::ANSWER_CANCEL => self.pending = None,
            _ => {}
        }
    }

    fn act(&mut self, msg: Msg) {
        if let Act::Scroll(dy) = msg.act {
            return self.scroll(msg.id, dy);
        }
        // Hover, press, release and routed keys click nothing: a hover over
        // Discard must not discard.
        if msg.act != Act::Activate {
            return;
        }
        if self.pending.is_some() {
            return self.answer(msg.id);
        }
        match msg.id {
            view::SAVE => {
                self.save();
            }
            view::RELOAD => {
                if let Some(path) = self.pages.open().cloned() {
                    self.request(Pending::Open(path));
                }
            }
            view::EDITOR => self.editing = true,
            id => self.choose(id),
        }
    }

    /// A press on the page list.
    fn choose(&mut self, id: Id) {
        let chosen = id
            .checked_sub(view::FIRST_PAGE)
            .and_then(|i| self.pages.paths().get(i as usize))
            .cloned();
        let Some(path) = chosen else { return };
        if self.dirty() && self.pages.open() == Some(&path) {
            return;
        }
        self.request(Pending::Open(path));
    }

    fn scroll(&mut self, id: Id, dy: f32) {
        match id {
            view::EDITOR => self.area.scroll(dy),
            view::PREVIEW => self.preview.scroll(dy),
            _ if dy.is_finite() => {
                let limit = view::list_limit(self.pages.paths().len(), self.size.1, self.scale);
                self.scrolled = (self.scrolled + dy).clamp(0.0, limit);
            }
            _ => {}
        }
    }

    /// A press at `at` in window px, before it is routed: places the caret
    /// when the editor is what is there.
    fn press(&mut self, at: (f32, f32)) {
        if self.pending.is_some() {
            return;
        }
        let Some(hit) = self.hits.iter().rev().find(|h| h.rect.contains(at.0, at.1)) else {
            return;
        };
        if hit.id != view::EDITOR {
            return;
        }
        let (x, y) = (at.0 - hit.rect.x, at.1 - hit.rect.y);
        self.editing = true;
        self.area.click(x, y, false, &self.font);
    }

    /// Whether typed text goes into a page.
    fn takes_text(&self) -> bool {
        self.pending.is_none() && self.editing && self.pages.open().is_some()
    }

    fn target(&self) -> Id {
        match self.takes_text() {
            true => FIRST_TARGET.wrapping_add(self.opened),
            false => WINDOW_TARGET,
        }
    }

    /// True when `typed` was used, so it is not also routed.
    fn key(&mut self, typed: &Typed, clipboard: &mut dyn Clipboard) -> bool {
        if self.pending.is_some() {
            let escaped = matches!(typed, Typed::Key(EditKey::Escape, _));
            if escaped {
                self.pending = None;
            }
            return escaped;
        }
        if !self.takes_text() {
            return self.shortcut(typed, clipboard);
        }
        self.notice.clear();
        match typed {
            Typed::Text(text) => self.insert(text),
            Typed::Key(key, mods) => self.edit_key(*key, *mods),
            Typed::Command(c, mods) => self.command(*c, *mods, clipboard),
        }
        self.preview.update(self.area.buffer().text());
        true
    }

    /// A key while the text does not have the keyboard: only the window's own
    /// shortcuts are used, and the rest is left to be routed.
    fn shortcut(&mut self, typed: &Typed, clipboard: &mut dyn Clipboard) -> bool {
        let Typed::Command(c @ ('s' | 'q' | 'w'), mods) = typed else {
            return false;
        };
        self.notice.clear();
        self.command(*c, *mods, clipboard);
        true
    }

    fn insert(&mut self, text: &str) {
        self.area.edit(&self.font, |b| b.insert(text));
    }

    fn edit_key(&mut self, key: EditKey, mods: Mods) {
        let newline = self.pages.newline();
        let motion = match key {
            EditKey::Left => Motion::Left,
            EditKey::Right => Motion::Right,
            EditKey::Up => Motion::Up,
            EditKey::Down => Motion::Down,
            EditKey::PageUp => Motion::PageUp,
            EditKey::PageDown => Motion::PageDown,
            EditKey::Home if mods.command => Motion::Start,
            EditKey::Home => Motion::Home,
            EditKey::End if mods.command => Motion::Finish,
            EditKey::End => Motion::End,
            EditKey::Backspace => return self.area.edit(&self.font, |b| b.backspace()),
            EditKey::Delete => return self.area.edit(&self.font, |b| b.delete()),
            EditKey::Enter => return self.insert(newline),
            EditKey::Tab if mods.shift => return,
            EditKey::Tab => return self.insert("\t"),
            EditKey::Escape => {
                self.editing = false;
                return;
            }
        };
        self.area.motion(motion, mods.shift, &self.font);
    }

    fn command(&mut self, c: char, mods: Mods, clipboard: &mut dyn Clipboard) {
        match c {
            's' => {
                self.save();
            }
            'q' | 'w' => self.request(Pending::Close),
            'a' => self.area.edit(&self.font, |b| b.select_all()),
            'z' if !mods.shift => self.area.edit(&self.font, |b| {
                b.undo();
            }),
            'z' | 'y' => self.area.edit(&self.font, |b| {
                b.redo();
            }),
            'c' => {
                self.copy(clipboard);
            }
            'x' => {
                if self.copy(clipboard) {
                    self.area.edit(&self.font, |b| b.backspace());
                }
            }
            'v' => self.paste(clipboard),
            _ => {}
        }
    }

    /// True when a selection reached the clipboard.
    fn copy(&mut self, clipboard: &mut dyn Clipboard) -> bool {
        let Some(selected) = self.area.buffer().selected() else {
            return false;
        };
        match clipboard.set_text(selected) {
            Ok(()) => true,
            Err(e) => {
                self.notice = format!("Not copied: {e}");
                false
            }
        }
    }

    /// Pastes with the page's own line breaks.
    fn paste(&mut self, clipboard: &mut dyn Clipboard) {
        match clipboard.get_text() {
            Ok(Some(text)) => {
                let unix = text.replace("\r\n", "\n").replace('\r', "\n");
                self.insert(&unix.replace('\n', self.pages.newline()));
            }
            Ok(None) => {}
            Err(e) => self.notice = format!("Not pasted: {e}"),
        }
    }

    /// The window for `size` at `scale`.
    fn screen(&mut self, size: (f32, f32), scale: f32) -> Node {
        (self.size, self.scale) = (size, scale);
        let (room, height) = view::area_size(size, scale);
        let preview_width = view::preview_width(room, scale);
        let width = room - preview_width;
        self.area
            .resize(width, height, view::text_px(scale), &self.font);
        if self.pending.is_some() {
            let name = self.pages.open().map_or("This page", |p| p.as_str());
            return view::question(&self.chrome, &self.font, scale, name);
        }
        let model = Model {
            pages: self.pages.paths(),
            open: self.pages.open(),
            area: &self.area,
            dirty: self.dirty(),
            preview: &mut self.preview,
            preview_size: (preview_width, height),
            editing: self.editing,
            notice: &self.notice,
            scrolled: self.scrolled,
        };
        view::view(model, &self.chrome, &self.font, scale, size.1)
    }

    /// Closes the window once a handler has decided to.
    fn leave(&self, cx: &mut Cx) {
        if self.quit {
            cx.window.close();
        }
    }
}

impl<S: DocStore> App for Editor<S> {
    fn view(&mut self, cx: &mut Cx) -> Node {
        self.screen(cx.size, cx.scale)
    }

    fn update(&mut self, msg: Msg, cx: &mut Cx) {
        self.act(msg);
        self.leave(cx);
    }

    fn present(&mut self, window: &Arc<Window>, frame: &Frame, font: &mut UiText) {
        self.hits.clone_from(&frame.hits);
        let size = window.inner_size();
        if self.presenter.is_none() {
            match CpuPresenter::new(window.clone(), 0xFF00_0000 | self.chrome.base) {
                Ok(presenter) => self.presenter = Some(presenter),
                Err(e) => return eprintln!("window: {e}"),
            }
        }
        let Some(presenter) = &mut self.presenter else {
            return;
        };
        if let Err(e) = presenter.present(frame, font, (size.width, size.height)) {
            eprintln!("window: {e}");
        }
    }

    fn text_target(&self) -> Option<Id> {
        Some(self.target())
    }

    fn typed(&mut self, typed: &Typed, cx: &mut Cx) -> bool {
        let used = self.key(typed, cx.clipboard);
        self.leave(cx);
        used
    }

    fn pressed(&mut self, at: (f32, f32), _cx: &mut Cx) {
        self.press(at);
    }

    fn close_requested(&mut self, _cx: &mut Cx) -> bool {
        self.may_close()
    }
}

/// Opens the window on the store at `db` and runs until it closes.
pub fn run(db: &Path) -> Result<(), String> {
    let failed = |e: Error| format!("{}: {e}", db.display());
    let store = SqliteStore::open_existing(db);
    let pages = store.and_then(Pages::new).map_err(failed)?;
    let font = UiText::embedded().ok_or("the embedded fonts did not parse")?;
    let config = Config {
        title: format!("rusty_wiki: {}", db.display()),
        size: (900.0, 600.0),
        flags: Default::default(),
        decorations: true,
    };
    shell::run(config, Editor::new(pages, font)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{compose, Rect};
    use rusty_render_host::clipboard::Memory;
    use rusty_ui::Key;

    const SIZE: (f32, f32) = (900.0, 600.0);
    const CONTROL: Mods = Mods {
        shift: false,
        command: true,
    };

    struct Fixture {
        editor: Editor<SqliteStore>,
        clipboard: Memory,
        db: std::path::PathBuf,
        _folder: tempfile::TempDir,
    }

    fn path(p: &str) -> DocPath {
        DocPath::parse(p).expect("path")
    }

    fn fixture() -> Fixture {
        let folder = tempfile::tempdir().expect("folder");
        let db = folder.path().join("notes.db");
        let mut store = SqliteStore::open(&db).expect("store");
        for (name, body) in [("a.md", "alpha\r\nbeta"), ("b.md", "bee")] {
            store.write(&path(name), body, None, 1).expect("write");
        }
        let font = UiText::embedded().expect("fonts");
        let editor = Editor::new(Pages::new(store).expect("list"), font);
        let mut fixture = Fixture {
            editor,
            clipboard: Memory::default(),
            db,
            _folder: folder,
        };
        fixture.show();
        fixture
    }

    #[test]
    fn live_preview_renders_the_unsaved_buffer_beside_the_source() {
        let mut f = fixture();
        f.command('a');
        f.type_text("# Draft");
        let source = f.rect(view::EDITOR);
        assert!(f.show().scene.items.iter().any(|item| matches!(item,
            rusty_render::Item::Text(t) if t.text == "Draft" && t.weight == rusty_render::Weight::Medium && t.x >= source.x + source.w)));
        assert_eq!(f.text(), "# Draft");
        assert_eq!(f.stored("a.md"), "alpha\r\nbeta");
    }

    #[test]
    fn preview_scroll_is_bounded_and_resets_on_reload() {
        let mut f = fixture();
        f.command('a');
        f.type_text(&format!("{}# End", "row\n".repeat(60)));
        let frame = f.show();
        let pane = frame
            .scrolls
            .iter()
            .find(|h| h.id == view::PREVIEW && h.rect.x > SIZE.0 / 2.0)
            .expect("preview scroll box");
        let id = pane.id;
        f.editor.scroll(id, 100000.0);
        assert!(f.show().scene.items.iter().any(|item| matches!(item,
            rusty_render::Item::Text(t) if t.text == "End" && t.x > SIZE.0 / 2.0)));
        assert_eq!(f.editor.scrolled, 0.0);
        f.click(view::RELOAD);
        f.click(view::ANSWER_DISCARD);
        assert!(f.show().scene.items.iter().any(|item| matches!(item,
            rusty_render::Item::Text(t) if t.text == "alpha" && t.x > SIZE.0 / 2.0)));
        let narrow = f.editor.screen((600.0, 500.0), 1.0);
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            w: 600.0,
            h: 500.0,
        };
        assert!(!compose(&narrow, bounds, &f.editor.font)
            .scrolls
            .iter()
            .any(|h| h.id == id));
    }

    impl Fixture {
        /// Lays the window out as the host does, and shows it.
        fn show(&mut self) -> Frame {
            let node = self.editor.screen(SIZE, 1.0);
            let bounds = Rect {
                x: 0.0,
                y: 0.0,
                w: SIZE.0,
                h: SIZE.1,
            };
            let frame = compose(&node, bounds, &self.editor.font);
            self.editor.hits.clone_from(&frame.hits);
            frame
        }

        fn rect(&mut self, id: Id) -> Rect {
            let frame = self.show();
            frame.hits.iter().find(|h| h.id == id).expect("shown").rect
        }

        /// A press and the message it routes to.
        fn click(&mut self, id: Id) {
            let r = self.rect(id);
            self.editor.press((r.x + 1.0, r.y + 1.0));
            self.editor.act(Msg {
                id,
                act: Act::Activate,
            });
            self.show();
        }

        /// True when the editor used it; the host routes the key otherwise.
        fn key(&mut self, typed: Typed) -> bool {
            let used =
                self.editor.text_target().is_some() && self.editor.key(&typed, &mut self.clipboard);
            self.show();
            used
        }

        fn type_text(&mut self, text: &str) {
            self.key(Typed::Text(text.into()));
        }

        fn press_key(&mut self, key: EditKey) {
            self.key(Typed::Key(key, Mods::default()));
        }

        fn command(&mut self, c: char) {
            self.key(Typed::Command(c, CONTROL));
        }

        fn text(&self) -> &str {
            self.editor.area.buffer().text()
        }

        fn stored(&self, name: &str) -> String {
            let store = SqliteStore::open(&self.db).expect("store");
            store.read(&path(name), None).expect("read").body
        }

        /// Another writer changes `name`.
        fn change_elsewhere(&self, name: &str, body: &str) {
            let mut store = SqliteStore::open(&self.db).expect("store");
            let head = store.read(&path(name), None).expect("read").rev.id;
            store
                .write(&path(name), body, Some(head), 2)
                .expect("write");
        }

        fn open_name(&self) -> &str {
            self.editor.pages.open().map_or("", DocPath::as_str)
        }
    }

    const SECOND: Id = view::FIRST_PAGE + 1;

    #[test]
    fn typing_and_saving_writes_the_page() {
        let mut f = fixture();
        assert_eq!(f.open_name(), "a.md");
        f.press_key(EditKey::End);
        f.type_text("!");
        f.press_key(EditKey::Enter);
        assert!(f.editor.dirty());
        f.command('s');
        assert_eq!(f.stored("a.md"), "alpha!\r\n\r\nbeta");
        assert!(!f.editor.dirty());
        assert_eq!(f.editor.notice, "Saved");
    }

    #[test]
    fn a_page_changed_elsewhere_keeps_both_texts() {
        let mut f = fixture();
        f.type_text("mine ");
        f.change_elsewhere("a.md", "theirs");
        f.command('s');
        assert_eq!(f.stored("a.md"), "theirs");
        assert_eq!(f.text(), "mine alpha\r\nbeta");
        assert!(f.editor.notice.starts_with("Not saved"));
        // Saving from the question fails the same way and does not move on.
        f.click(SECOND);
        f.click(view::ANSWER_SAVE);
        assert_eq!(f.open_name(), "a.md");
        assert_eq!(f.text(), "mine alpha\r\nbeta");
        f.click(view::RELOAD);
        f.click(view::ANSWER_DISCARD);
        assert_eq!(f.text(), "theirs");
    }

    #[test]
    fn leaving_unsaved_text_asks_first() {
        let mut f = fixture();
        f.click(SECOND);
        assert_eq!(f.open_name(), "b.md", "clean: no question");
        f.type_text("new ");
        f.click(view::FIRST_PAGE);
        assert_eq!(f.editor.pending, Some(Pending::Open(path("a.md"))));
        let asked = f.show();
        let shown: Vec<Id> = asked.hits.iter().map(|h| h.id).collect();
        assert_eq!(
            shown,
            [view::ANSWER_SAVE, view::ANSWER_DISCARD, view::ANSWER_CANCEL]
        );
        f.click(view::ANSWER_CANCEL);
        assert_eq!((f.open_name(), f.text()), ("b.md", "new bee"));
        f.click(view::FIRST_PAGE);
        f.click(view::ANSWER_SAVE);
        assert_eq!(f.open_name(), "a.md");
        assert_eq!(f.stored("b.md"), "new bee");
    }

    #[test]
    fn only_an_activation_answers_the_unsaved_question() {
        let mut f = fixture();
        f.type_text("mine ");
        f.click(SECOND);
        assert!(f.editor.pending.is_some());
        let (x, y) = (1.0, 1.0);
        for act in [
            Act::Hover { x, y },
            Act::Press { x, y },
            Act::Release { x, y },
            Act::Key(Key::Escape),
            Act::Key(Key::Down),
        ] {
            for id in [view::ANSWER_DISCARD, view::ANSWER_SAVE] {
                f.editor.act(Msg { id, act });
            }
        }
        assert!(f.editor.pending.is_some(), "still asking");
        assert_eq!(f.open_name(), "a.md");
        assert_eq!(f.text(), "mine alpha\r\nbeta");
        assert_eq!(f.stored("a.md"), "alpha\r\nbeta");
    }

    #[test]
    fn closing_by_the_window_or_a_key_takes_the_same_question() {
        let mut f = fixture();
        assert!(f.editor.may_close());
        f.command('q');
        assert!(f.editor.quit, "nothing to lose");

        let mut f = fixture();
        f.type_text("x");
        assert!(!f.editor.may_close());
        assert!(!f.editor.may_close(), "asked again, still asking");
        f.press_key(EditKey::Escape);
        assert_eq!((f.editor.pending.clone(), f.editor.quit), (None, false));
        f.command('w');
        assert_eq!(f.editor.pending, Some(Pending::Close));
        f.click(view::ANSWER_DISCARD);
        assert!(f.editor.quit);
        assert_eq!(f.stored("a.md"), "alpha\r\nbeta");
    }

    #[test]
    fn a_press_places_the_caret_where_it_is_drawn() {
        let mut f = fixture();
        f.press_key(EditKey::Escape);
        assert!(!f.editor.takes_text());
        let editor = f.rect(view::EDITOR);
        assert!(
            editor.x > 200.0 && editor.y > 40.0,
            "past the list and the bar"
        );
        // The start of the second line, from a window position.
        f.editor.press((editor.x + 1.0, editor.y + 22.0));
        assert_eq!(f.editor.area.buffer().caret(), 7);
        assert!(f.editor.takes_text(), "the press takes the keys back");
        // A press on the toolbar or the list moves no caret.
        f.click(view::SAVE);
        let r = f.rect(view::RELOAD);
        f.editor.press((r.x + 1.0, r.y + 1.0));
        assert_eq!(f.editor.area.buffer().caret(), 7);
    }

    #[test]
    fn cut_copy_and_paste_keep_the_pages_line_breaks() {
        let mut f = fixture();
        f.command('a');
        f.command('c');
        f.command('x');
        assert_eq!(f.text(), "");
        f.command('z');
        assert_eq!(f.text(), "alpha\r\nbeta");
        f.clipboard.set_text("one\ntwo\r\n").expect("set");
        // Undo put the caret back at the end; go to the end of the first line.
        f.key(Typed::Key(EditKey::Home, CONTROL));
        f.press_key(EditKey::End);
        f.command('v');
        assert_eq!(f.text(), "alphaone\r\ntwo\r\n\r\nbeta");
    }

    #[test]
    fn each_opened_page_is_a_new_text_target() {
        let mut f = fixture();
        let first = f.editor.target();
        f.click(SECOND);
        assert_ne!(f.editor.target(), first);
        f.press_key(EditKey::Escape);
        assert_eq!(f.editor.target(), WINDOW_TARGET);
    }

    #[test]
    fn the_window_shortcuts_work_after_escape() {
        let mut f = fixture();
        f.type_text("x");
        f.press_key(EditKey::Escape);
        // Left to be routed: Tab, Enter and text reach the buttons and list.
        assert!(!f.key(Typed::Key(EditKey::Tab, Mods::default())));
        assert!(!f.key(Typed::Text(" ".into())));
        assert!(!f.key(Typed::Command('v', CONTROL)));
        assert_eq!(f.text(), "xalpha\r\nbeta");
        f.command('s');
        assert_eq!(f.stored("a.md"), "xalpha\r\nbeta");
        f.click(view::EDITOR);
        f.type_text("y");
        f.press_key(EditKey::Escape);
        f.command('w');
        assert_eq!(f.editor.pending, Some(Pending::Close));
        assert!(!f.key(Typed::Command('s', CONTROL)), "the question waits");
        assert!(!f.key(Typed::Command('q', CONTROL)));
        f.press_key(EditKey::Escape);
        assert_eq!((f.editor.pending.clone(), f.editor.quit), (None, false));
    }

    #[test]
    fn a_store_with_no_pages_opens_and_takes_no_text() {
        let store = rusty_vmd::MemStore::new();
        let font = UiText::embedded().expect("fonts");
        let mut editor = Editor::new(Pages::new(store).expect("list"), font);
        let _ = editor.screen(SIZE, 1.5);
        assert!(!editor.takes_text());
        assert!(editor.may_close());
    }

    #[test]
    fn what_is_not_a_store_is_refused_and_left_alone() {
        let folder = tempfile::tempdir().expect("folder");
        let files = || std::fs::read_dir(folder.path()).expect("list").count();
        let db = folder.path().join("none.db");
        assert!(run(&db).expect_err("missing").contains("no such file"));
        assert_eq!(files(), 0);
        for body in [&b""[..], b"not a database"] {
            std::fs::write(&db, body).expect("write");
            assert!(run(&db).is_err());
            assert_eq!(std::fs::read(&db).expect("read"), body);
            assert_eq!(files(), 1);
        }
    }
}
