//! The tab, its painter and the one read in flight.

use rusty_board_ui::paint::{INSET, STRIP_H, extra, paint, scene, scroll, size, visible};
use rusty_board_ui::tab::{Key as TabKey, Tab};
use rusty_render::{Chrome, Scene, Theme, UiText};
use rusty_ui::Skin;

/// A key the page may send. Nothing here writes: a comment, a move and an
/// approval are not on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Refresh,
    Cycle,
    Enter,
}

impl Key {
    /// The page's key number (the order above, from 1).
    pub fn from_code(code: u32) -> Option<Self> {
        Some(match code {
            1 => Self::Up,
            2 => Self::Down,
            3 => Self::Left,
            4 => Self::Right,
            5 => Self::Refresh,
            6 => Self::Cycle,
            7 => Self::Enter,
            _ => return None,
        })
    }
}

/// A read for the page to make: `POST /api/<op>` with `args` as the JSON body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    /// Echo it to [`Host::reply`]; an answer to any other is dropped.
    pub seq: u32,
    pub op: &'static str,
    pub args: Option<String>,
}

/// The painted view: `width * height` RGBA pixels, row-major. Corners the
/// view leaves see-through have alpha 0.
pub struct Frame<'a> {
    pub width: usize,
    pub height: usize,
    pub rgba: &'a [u8],
}

pub struct Host {
    tab: Tab,
    text: UiText,
    chrome: Chrome,
    skip: usize,
    scale: f32,
    /// The canvas, in px.
    canvas: (f32, f32),
    seq: u32,
    /// The number of the read out, if any.
    out: Option<u32>,
    ask: Option<Ask>,
    rgba: Vec<u8>,
    size: (usize, usize),
    dirty: bool,
}

impl Host {
    /// A host with nothing read, drawing with the interface font's regular
    /// and medium faces (TrueType bytes the page fetched, so the module does
    /// not carry them); `None` if either does not parse.
    pub fn new(regular: &[u8], medium: &[u8]) -> Option<Self> {
        Some(Self {
            tab: Tab::default(),
            text: UiText::from_bytes(regular, medium)?,
            chrome: Chrome::from_theme(&Theme::default()),
            skip: 0,
            scale: 1.0,
            canvas: (1.0, 1.0),
            seq: 0,
            out: None,
            ask: None,
            rgba: Vec::new(),
            size: (0, 0),
            dirty: true,
        })
    }

    /// The canvas is `w` by `h` px at device scale `scale`.
    pub fn resize(&mut self, w: f32, h: f32, scale: f32) {
        self.canvas = (w.max(1.0), h.max(1.0));
        self.scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        self.dirty = true;
    }

    /// Paint again at the next [`Host::frame`] or [`Host::scene`], as when a
    /// GPU frame was not shown.
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// Read everything afresh; what was last read stays up meanwhile.
    pub fn start(&mut self) {
        let read = self.tab.start();
        self.send(read);
    }

    /// Check what changed on the board. The page calls it on a timer.
    pub fn poll(&mut self) {
        if self.out.is_none() {
            let read = self.tab.poll();
            self.send(read);
        }
    }

    pub fn key(&mut self, key: Key) {
        // A card's comment, move and approval start on these keys in an open
        // card; this host is read-only, so they do nothing there.
        if self.tab.shown().detail.is_some() && matches!(key, Key::Enter | Key::Right) {
            return;
        }
        let key = match key {
            Key::Up => TabKey::Up,
            Key::Down => TabKey::Down,
            Key::Left => TabKey::Left,
            Key::Right => TabKey::Right,
            Key::Refresh => TabKey::Refresh,
            Key::Cycle => TabKey::Cycle,
            Key::Enter => TabKey::Enter,
        };
        self.dirty = true;
        let read = self.tab.key(key);
        self.send(read);
    }

    /// The page's answer to the read numbered `seq`: the body, or why not. An
    /// answer to a read no longer out is dropped.
    pub fn reply(&mut self, seq: u32, reply: Result<&str, &str>) {
        if self.out != Some(seq) {
            return;
        }
        self.out = None;
        self.dirty = true;
        let next = self.tab.reply(reply);
        self.send(next);
    }

    /// The read the page should make now, if any. Taken once.
    pub fn take_ask(&mut self) -> Option<Ask> {
        self.ask.take()
    }

    fn send(&mut self, read: Option<rusty_board_ui::Read>) {
        let Some(read) = read else { return };
        self.seq = self.seq.wrapping_add(1).max(1);
        self.out = Some(self.seq);
        self.ask = Some(Ask {
            seq: self.seq,
            op: read.op(),
            args: read.args(),
        });
    }

    /// What is on screen as JSON, for the page's accessibility mirror
    /// ([`crate::mirror`]).
    pub fn mirror(&self) -> String {
        crate::mirror::json(&self.tab.shown())
    }

    /// The painted view, repainted if anything changed since the last call.
    /// The `bool` is whether it was.
    pub fn frame(&mut self) -> (Frame<'_>, bool) {
        let repainted = self.dirty;
        if self.dirty {
            self.repaint();
        }
        let (width, height) = self.size;
        (
            Frame {
                width,
                height,
                rgba: &self.rgba,
            },
            repainted,
        )
    }

    /// The view as a scene for a GPU backend, with its size in px and the
    /// text to draw it with; `None` if nothing changed since the last frame
    /// or scene. The CPU path is [`Host::frame`].
    pub fn scene(&mut self) -> Option<(Scene, (u32, u32), &mut UiText)> {
        if !self.dirty {
            return None;
        }
        self.dirty = false;
        let (s, what) = (self.scale, self.tab.shown());
        let view = self.view_px();
        let (_, h) = size(view, s);
        let picked = what.lines.iter().position(|l| l.picked).unwrap_or(0);
        self.skip = scroll(self.skip, picked, visible(h, s, extra(&what)));
        let (scene, (w, h)) = scene(
            &what,
            self.skip,
            Skin::new(&self.chrome, s),
            &mut self.text,
            view,
        );
        Some((scene, (w as u32, h as u32), &mut self.text))
    }

    /// The view the tab is laid out in. The tab's own insets and strip
    /// belong to Wheelhouse's window: ask for a view that leaves the canvas
    /// exactly.
    fn view_px(&self) -> (f32, f32) {
        let s = self.scale;
        (
            self.canvas.0 + 2.0 * INSET * s,
            self.canvas.1 + (STRIP_H + INSET) * s,
        )
    }

    fn repaint(&mut self) {
        self.dirty = false;
        let (s, what) = (self.scale, self.tab.shown());
        let view = self.view_px();
        let (_, h) = size(view, s);
        let picked = what.lines.iter().position(|l| l.picked).unwrap_or(0);
        self.skip = scroll(self.skip, picked, visible(h, s, extra(&what)));
        let pixmap = paint(
            &what,
            self.skip,
            Skin::new(&self.chrome, s),
            &mut self.text,
            view,
        );
        self.size = (pixmap.width, pixmap.height);
        self.rgba.clear();
        self.rgba.reserve(pixmap.pixels().len() * 4);
        for &px in pixmap.pixels() {
            // A see-through pixel has its top byte set.
            let alpha = if px >> 24 == 0 { 255 } else { 0 };
            self.rgba
                .extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, px as u8, alpha]);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const PROJECTS: &str = r#"{"projects":{"wheelhouse":{}}}"#;
    const COLUMNS: &str = r#"{"columns":[{"id":"ready","label":"Ready","kind":"queue"},
        {"id":"done","label":"Done","kind":"done"}]}"#;
    const CARDS: &str = r#"{"cards":[
        {"number":1,"title":"First card","project":"wheelhouse","column":"ready","tags":[]},
        {"number":2,"title":"Second card","project":"wheelhouse","column":"ready","tags":[]}]}"#;
    const MILESTONES: &str = r#"{"milestones":[]}"#;
    const WHOAMI: &str = r#"{"authenticated":true,"capabilities":[]}"#;
    const EVENTS: &str = r#"{"events":[],"cursor":"0"}"#;

    pub(crate) const REGULAR: &[u8] =
        include_bytes!("../../../libs/ui/rusty_render/assets/fonts/InstrumentSans-Regular.ttf");
    pub(crate) const MEDIUM: &[u8] =
        include_bytes!("../../../libs/ui/rusty_render/assets/fonts/InstrumentSans-Medium.ttf");

    fn host() -> Host {
        let mut h = Host::new(REGULAR, MEDIUM).expect("fonts");
        h.resize(480.0, 320.0, 1.0);
        h
    }

    /// Answer every read the host asks for with the canned body for its op.
    fn answer(h: &mut Host) -> Vec<&'static str> {
        let mut ops = vec![];
        while let Some(ask) = h.take_ask() {
            ops.push(ask.op);
            let body = match ask.op {
                "board_projects" => PROJECTS,
                "board_columns" => COLUMNS,
                "board_list" => CARDS,
                "board_milestones" => MILESTONES,
                "board_events" => EVENTS,
                "board_whoami" => WHOAMI,
                other => panic!("unexpected read {other}"),
            };
            h.reply(ask.seq, Ok(body));
        }
        ops
    }

    #[test]
    fn a_start_reads_the_board_and_paints_its_columns() {
        let mut h = host();
        let blank = h.frame().0.rgba.to_vec();
        h.start();
        let ops = answer(&mut h);
        assert_eq!(ops[0], "board_projects");
        assert!(ops.contains(&"board_columns") && ops.contains(&"board_list"));
        let (frame, repainted) = h.frame();
        assert!(repainted);
        assert_eq!((frame.width, frame.height), (480, 320));
        assert_eq!(frame.rgba.len(), 480 * 320 * 4);
        assert_ne!(frame.rgba, &blank[..], "the cards changed the picture");
    }

    #[test]
    fn an_unchanged_view_is_not_repainted() {
        let mut h = host();
        assert!(h.frame().1);
        assert!(!h.frame().1);
        h.resize(300.0, 200.0, 1.0);
        let (frame, repainted) = h.frame();
        assert!(repainted);
        assert_eq!((frame.width, frame.height), (300, 200));
    }

    #[test]
    fn the_rounded_corner_is_see_through_and_the_middle_is_not() {
        let mut h = host();
        let (frame, _) = h.frame();
        assert_eq!(frame.rgba[3], 0, "the corner pixel");
        let mid = (160 * 480 + 240) * 4;
        assert_eq!(frame.rgba[mid + 3], 255);
    }

    #[test]
    fn a_reply_to_a_read_no_longer_out_is_dropped() {
        let mut h = host();
        h.start();
        let first = h.take_ask().expect("an ask");
        h.reply(first.seq.wrapping_add(7), Ok(PROJECTS));
        assert!(h.take_ask().is_none(), "a stranger's answer starts nothing");
        h.reply(first.seq, Ok(PROJECTS));
        assert_eq!(h.take_ask().expect("the next read").op, "board_columns");
        h.reply(first.seq, Ok(PROJECTS));
        assert!(h.take_ask().is_none(), "the same answer twice is dropped");
    }

    #[test]
    fn a_failed_read_is_shown_not_retried() {
        let mut h = host();
        h.start();
        let ask = h.take_ask().expect("an ask");
        h.reply(ask.seq, Err("This board needs a token."));
        assert!(h.take_ask().is_none());
        assert!(matches!(
            h.tab.shown().status,
            rusty_board_ui::tab::Status::Failed(_)
        ));
    }

    #[test]
    fn poll_waits_while_a_read_is_out() {
        let mut h = host();
        h.start();
        h.poll();
        assert_eq!(h.take_ask().expect("the start").op, "board_projects");
        assert!(h.take_ask().is_none());
    }

    #[test]
    fn no_key_in_an_open_card_starts_a_comment_or_a_move() {
        let mut h = host();
        h.start();
        answer(&mut h);
        h.key(Key::Enter);
        // Whatever the board says about the card, Enter and Right do nothing in it.
        let ask = h.take_ask().expect("the card read");
        assert_eq!(ask.op, "card_get");
        h.reply(
            ask.seq,
            Ok(r#"{"card":{"number":1,"title":"First card","project":"wheelhouse","column":"ready","comments":[],"tags":[]}}"#),
        );
        assert!(h.tab.shown().detail.is_some());
        for key in [Key::Enter, Key::Right, Key::Enter] {
            h.key(key);
        }
        assert!(!h.tab.captures_text(), "no comment is being written");
        assert!(h.take_ask().is_none());
    }

    #[test]
    fn key_codes_map_and_unknown_ones_do_not() {
        assert_eq!(Key::from_code(1), Some(Key::Up));
        assert_eq!(Key::from_code(7), Some(Key::Enter));
        assert_eq!(Key::from_code(0), None);
        assert_eq!(Key::from_code(8), None);
    }
}
