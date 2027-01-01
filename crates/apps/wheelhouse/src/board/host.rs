//! The Mill Board tab as the window hosts it: runs each read the controller
//! asks for on a worker thread (the board client blocks), paints the result,
//! and drops it all on close. Its writes are the confirmed Move (W3) and Comment (W2): one
//! closed [`Write`](super::Write), run once, its answer settled by the tab.

use std::any::Any;
use std::time::{Duration, Instant};

use super::Read;
use super::Write;
use super::raster::Raster;
use crate::lel::{Board, NO_BOARD};
use rusty_board_ui::Reply;
use rusty_board_ui::paint::{
    INSET, STRIP_H, Target, extra, row_px, scroll, size, view_with, visible,
};
use rusty_board_ui::tab::{Key, Shown, Tab};
use rusty_term::gui::{
    Chrome, ExternalTab, Focus, Input, Pixmap, Poster, Rect, Route, Skin, TabConfirm, TabKey,
    TabPointer, UiText, compose,
};

/// The board's answer to a write, as the worker posts it (a read's is `(u64, Reply)`).
struct Wrote(u64, Reply);

/// How often a shown tab asks the board what changed.
const POLL: Duration = Duration::from_secs(20);

/// Whether a settings page or menu covers the tab, and the read that came
/// due meanwhile: it waits there so nothing is read for a page nobody sees.
#[derive(Debug, Default)]
struct Cover {
    on: bool,
    held: Option<Read>,
}

impl Cover {
    /// The read to send now: `next`, or nothing if the tab is covered, when
    /// it is kept for [`release`](Self::release).
    fn route(&mut self, next: Option<Read>) -> Option<Read> {
        if !self.on {
            return next;
        }
        self.held = next.or(self.held.take());
        None
    }

    /// The kept read, once the tab is uncovered and still wants its reply
    /// (`wanted`): one the tab dropped meanwhile is forgotten.
    fn release(&mut self, wanted: bool) -> Option<Read> {
        if self.on {
            return None;
        }
        self.held.take().filter(|_| wanted)
    }

    /// A newer read went out: the kept one is superseded and must not follow
    /// it, or its reply would be taken for the newer read's.
    fn supersede(&mut self) {
        self.held = None;
    }
}

/// The status bar under the page, which the page must stop above.
const RIBBON_H: f32 = 34.0;

/// What a painting was made for: colours, DPI scale, window size, scroll and content.
type Look = (Chrome, f32, usize, usize, usize, Shown);

/// `look` drawn by `raster`.
fn draw(
    raster: &mut Raster,
    text: &mut UiText,
    chrome: &Chrome,
    scale: f32,
    view: (f32, f32),
    look: &Look,
) -> Pixmap {
    raster.paint(&look.5, look.4, Skin::new(chrome, scale), text, view)
}

pub struct BoardHost {
    tab: Tab,
    board: Option<Board>,
    text: UiText,
    raster: Raster,
    open: bool,
    /// The number of the read out, if any: a reply to another is dropped.
    out: Option<u64>,
    /// The write out, if any. Unlike a read it outlives a hidden tab: its
    /// answer is settled whenever it lands and the write is never resent.
    writing: Option<u64>,
    seq: u64,
    skip: usize,
    scale: f32,
    painted: Option<(Look, Pixmap)>,
    /// When the next change check is due; only while the tab is shown.
    due: Option<Instant>,
    /// A settings page or menu hides the tab: nothing is read for it.
    cover: Cover,
}

impl BoardHost {
    /// A closed tab for `board` (`None`: every read fails with the note that
    /// none is set), its glass chrome shaped by `flags`; `None` if the interface
    /// font is broken.
    pub fn new(board: Option<Board>, flags: rusty_board_ui::Flags) -> Option<Self> {
        Some(Self {
            tab: Tab::default(),
            board,
            text: UiText::embedded()?,
            raster: Raster::new(flags),
            open: false,
            out: None,
            writing: None,
            seq: 0,
            skip: 0,
            scale: 1.0,
            painted: None,
            due: None,
            cover: Cover::default(),
        })
    }

    /// This tab asking `opacity` of its content panel (`panel_opacity` in the
    /// config, D1142): 1.0 is the opaque default; below it the panel is glass,
    /// clamped to the tested floor, unless reduced transparency or increased
    /// contrast is on.
    pub fn with_panel_opacity(mut self, opacity: f32) -> Self {
        self.raster = self.raster.with_panel(opacity);
        self
    }

    /// Run `read` on a worker thread. With no board set the reply is that,
    /// at once, and whatever it asks next is handled the same way.
    fn send(&mut self, mut read: Option<Read>, poster: &Poster) {
        while let Some(r) = read {
            self.cover.supersede();
            self.seq += 1;
            let seq = self.seq;
            let Some(board) = self.board.clone() else {
                self.out = None;
                read = self.tab.reply(Err(NO_BOARD));
                continue;
            };
            self.out = Some(seq);
            let poster = poster.clone();
            std::thread::spawn(move || poster.post(Box::new((seq, board.run_read(&r)))));
            return;
        }
    }
}

impl BoardHost {
    /// Pick what is under the page point `(x, y)`: the layout is rebuilt from
    /// what was last painted, so a click lands on what the user saw.
    fn click(&mut self, x: f32, y: f32) {
        let Some((look, _)) = &self.painted else {
            return;
        };
        let (chrome, scale, w, h, skip, what) = look;
        let skin = Skin::new(chrome, *scale);
        // The glass panel changes colours, not the layout, so the plain tree
        // has the same hits as what was painted.
        let tree = view_with(what, *skip, skin, self.raster.glass(), &self.text, (*w, *h));
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: *w as f32,
            h: *h as f32,
        };
        let frame = compose(&tree, whole, &self.text);
        let Some(msg) = frame.route(&mut Focus::default(), Input::Click { x, y }) else {
            return;
        };
        match Target::from_id(msg.id) {
            Some(Target::Column(i)) => self.tab.pick_column(i),
            Some(Target::Card(i)) => self.tab.pick_row(i),
            None => return,
        }
        self.painted = None;
    }

    /// Move the pick by the rows `dy` px (positive: content up) spans, at
    /// least one when it moved at all.
    fn wheel(&mut self, dy: f32) {
        let rows = (dy.abs() / row_px(self.scale)).ceil() as isize;
        if rows == 0 {
            return;
        }
        self.tab.wheel(if dy > 0.0 { rows } else { -rows });
        self.painted = None;
    }

    /// Run `write` on a worker thread: once, never again. With no board set
    /// the answer is that, at once.
    fn send_write(&mut self, write: Write, poster: &Poster) {
        self.cover.supersede();
        self.seq += 1;
        let seq = self.seq;
        let Some(board) = self.board.clone() else {
            let next = self.tab.wrote(&Reply::failed(NO_BOARD));
            return self.send(next, poster);
        };
        self.writing = Some(seq);
        let poster = poster.clone();
        std::thread::spawn(move || poster.post(Box::new(Wrote(seq, board.run_write(&write)))));
    }
}

fn mapped(key: TabKey) -> Option<Key> {
    Some(match key {
        TabKey::Up => Key::Up,
        TabKey::Down => Key::Down,
        TabKey::Left => Key::Left,
        TabKey::Right => Key::Right,
        TabKey::Refresh => Key::Refresh,
        TabKey::Cycle => Key::Cycle,
        TabKey::Enter => Key::Enter,
        TabKey::Approve => Key::Approve,
        TabKey::Backspace => Key::Backspace,
        TabKey::Escape => Key::Escape,
        _ => return None,
    })
}

impl ExternalTab for BoardHost {
    fn title(&self) -> &'static str {
        "mill board"
    }

    fn covered(&mut self, covered: bool) {
        self.cover.on = covered;
    }

    /// While shown, check the board's event log every [`POLL`]; hidden, never.
    fn tick(&mut self, now: Instant, poster: &Poster) -> Option<Instant> {
        let due = self.due?;
        if let Some(held) = self.cover.release(self.tab.busy()) {
            self.send(Some(held), poster);
        }
        if now < due {
            return Some(due);
        }
        let next = now + POLL;
        self.due = Some(next);
        if self.out.is_none() && !self.cover.on {
            let read = self.tab.poll();
            self.send(read, poster);
        }
        Some(next)
    }

    fn is_open(&self) -> bool {
        self.open
    }

    /// Show the tab and read afresh; what was last read stays up meanwhile.
    fn open(&mut self, poster: &Poster) {
        if self.open {
            return;
        }
        self.open = true;
        self.painted = None;
        self.due = Some(Instant::now() + POLL);
        let read = self.tab.start();
        self.send(read, poster);
    }

    /// Hide the tab: a read still out is dropped when it lands, and no call
    /// is made while it is hidden. A write still out is kept: its answer is
    /// settled when it lands and shown when the tab is shown again, after
    /// the re-read that opening makes.
    fn close(&mut self) {
        self.open = false;
        self.due = None;
        self.cover = Cover::default();
        self.out = None;
        self.painted = None;
        self.tab.cancel();
    }

    fn confirm(&self) -> Option<TabConfirm> {
        let (title, body, button) = self.tab.confirm()?;
        Some(TabConfirm {
            title,
            body,
            buttons: vec!["Cancel".into(), button.into()],
            lead: 1,
        })
    }

    fn key(&mut self, key: TabKey, poster: &Poster) {
        if let TabKey::Pick(n) = key {
            self.painted = None;
            if let Some(write) = self.tab.pick(n) {
                self.send_write(write, poster);
            }
            return;
        }
        let Some(key) = mapped(key) else {
            return;
        };
        self.painted = None;
        let read = self.tab.key(key);
        self.send(read, poster);
        if let Some(write) = self.tab.outgoing() {
            self.send_write(write, poster);
        }
    }

    /// A click on a column or a card row picks it; the wheel moves the pick.
    /// Reading a card, writing and leaving an open card stay the keys' (D1171).
    fn pointer(&mut self, pointer: TabPointer, _poster: &Poster) {
        match pointer {
            TabPointer::Press { x, y } => self.click(x, y),
            TabPointer::Wheel { dy, .. } => self.wheel(dy),
            TabPointer::Move { .. } | TabPointer::Release { .. } => {}
        }
    }

    fn captures_text(&self) -> bool {
        self.open && self.tab.captures_text()
    }

    fn text(&mut self, text: &str, _poster: &Poster) {
        self.painted = None;
        self.tab.text(text);
    }

    fn event(&mut self, payload: Box<dyn Any + Send>, poster: &Poster) {
        let payload = match payload.downcast::<Wrote>() {
            Ok(w) => {
                let Wrote(seq, reply) = *w;
                if self.writing == Some(seq) {
                    self.writing = None;
                    self.painted = None;
                    let mut next = self.tab.wrote(&reply);
                    // No card open: the snapshot is stale, read it now if shown.
                    if next.is_none() && self.open && self.tab.stale() {
                        next = self.tab.poll();
                    }
                    let next = self.cover.route(next);
                    // Hidden: nothing is read; opening the tab reads afresh.
                    if self.open {
                        self.send(next, poster);
                    }
                }
                return;
            }
            Err(other) => other,
        };
        let Ok(reply) = payload.downcast::<(u64, Reply)>() else {
            return;
        };
        let (seq, reply) = *reply;
        if self.out != Some(seq) {
            return;
        }
        self.out = None;
        self.painted = None;
        let next = self.tab.reply(if reply.ok {
            Ok(&reply.body)
        } else {
            Err(&reply.body)
        });
        let next = self.cover.route(next);
        self.send(next, poster);
    }

    fn repaint(&mut self, chrome: Chrome, scale: f32, view: (f32, f32)) {
        if !self.open {
            return;
        }
        // The page stops above the status bar, as the "let em loose" page does.
        let view = (view.0, (view.1 - RIBBON_H * scale).max(1.0));
        let mut what = self.tab.shown();
        what.backend = Some(self.raster.backend());
        let (w, h) = size(view, scale);
        let picked = what.lines.iter().position(|l| l.picked).unwrap_or(0);
        self.skip = scroll(self.skip, picked, visible(h, scale, extra(&what)));
        let look = (chrome, scale, w, h, self.skip, what);
        if matches!(&self.painted, Some((l, _)) if *l == look) {
            return;
        }
        self.scale = scale;
        let mut look = look;
        let mut pixmap = draw(
            &mut self.raster,
            &mut self.text,
            &chrome,
            scale,
            view,
            &look,
        );
        // A GPU that failed mid-painting left the CPU's frame: say CPU.
        let after = self.raster.backend();
        if look.5.backend != Some(after) {
            look.5.backend = Some(after);
            pixmap = draw(
                &mut self.raster,
                &mut self.text,
                &chrome,
                scale,
                view,
                &look,
            );
        }
        self.painted = Some((look, pixmap));
    }

    fn painted(&self) -> Option<(&Pixmap, (usize, usize))> {
        let (_, pixmap) = self.painted.as_ref()?;
        let at = (
            (INSET * self.scale).round() as usize,
            ((STRIP_H + INSET) * self.scale).round() as usize,
        );
        Some((pixmap, at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_term::core::Theme;

    #[test]
    fn the_page_stops_above_the_status_bar() {
        let mut host = BoardHost::new(None, rusty_board_ui::Flags::default()).expect("font");
        host.open = true;
        host.repaint(Chrome::from_theme(&Theme::default()), 1.0, (900.0, 1000.0));
        let (pixmap, at) = host.painted().expect("painted");
        // It ends where the 34 px status bar begins.
        assert_eq!(at.1 + pixmap.height, 1000 - 34);
    }

    #[test]
    fn a_read_that_comes_due_under_a_cover_waits_for_it_to_lift() {
        let mut c = Cover::default();
        let read = Read::Projects;
        assert_eq!(c.route(Some(read.clone())), Some(read.clone()), "uncovered");
        c.on = true;
        assert_eq!(c.route(Some(read.clone())), None, "covered: held");
        assert_eq!(c.release(true), None, "still covered");
        c.on = false;
        assert_eq!(c.release(true), Some(read), "uncovered: sent once");
        assert_eq!(c.release(true), None);
        c.on = true;
        assert_eq!(c.route(None), None, "the chain ended: nothing to hold");
    }

    #[test]
    fn a_held_read_is_not_sent_after_the_tab_dropped_it_or_a_newer_read_went_out() {
        let card = |id: &str| Read::Card { id: id.into() };
        let mut c = Cover {
            on: true,
            ..Cover::default()
        };
        c.route(Some(card("old")));
        c.on = false;
        assert_eq!(c.release(false), None, "the tab went back to the list");
        c.on = true;
        c.route(Some(card("old")));
        c.on = false;
        c.supersede();
        assert_eq!(c.release(true), None, "a newer pick went out first");
    }

    #[test]
    fn only_the_boards_keys_are_mapped() {
        assert_eq!(mapped(TabKey::Left), Some(Key::Left));
        assert_eq!(mapped(TabKey::Cycle), Some(Key::Cycle));
        assert_eq!(mapped(TabKey::Approve), Some(Key::Approve));
        assert_eq!(mapped(TabKey::Enter), Some(Key::Enter));
        assert_eq!(mapped(TabKey::Backspace), Some(Key::Backspace));
        assert_eq!(mapped(TabKey::Escape), Some(Key::Escape));
        assert_eq!(mapped(TabKey::Pick(1)), None);
    }

    /// A host showing three cards in Ready, painted at scale 1.
    fn listed() -> BoardHost {
        let mut host = BoardHost::new(None, rusty_board_ui::Flags::default()).expect("font");
        let mut read = host.tab.start();
        let mut replies = [
            r#"{"projects":{"p":{}}}"#,
            r#"{"columns":[{"id":"ready","label":"Ready","kind":"queue"},{"id":"done","label":"Done","kind":"done"}]}"#,
            r#"{"cards":[{"number":1,"title":"A","project":"p","column":"ready","tags":[]},{"number":2,"title":"B","project":"p","column":"ready","tags":[]},{"number":3,"title":"C","project":"p","column":"done","tags":[]}]}"#,
        ]
        .into_iter();
        while read.is_some() {
            let body = replies.next().unwrap_or(r#"{"cards":[],"milestones":[]}"#);
            read = host.tab.reply(Ok(body));
        }
        host.open = true;
        host.repaint(Chrome::from_theme(&Theme::default()), 1.0, (1200.0, 800.0));
        host
    }

    fn picked(host: &BoardHost) -> Option<usize> {
        host.tab.shown().lines.iter().position(|l| l.picked)
    }

    #[test]
    fn a_click_on_a_card_row_picks_it_and_the_wheel_moves_the_pick() {
        let mut host = listed();
        assert_eq!(picked(&host), Some(0));
        // The cards start below the heading, the panels and the column strip.
        let s = host.scale;
        let y = |row: usize| (40.0 + 32.0 + 16.0 + 48.0 * (row as f32 + 0.5)) * s;
        host.click(100.0, y(1));
        assert_eq!(picked(&host), Some(1));
        assert!(host.painted.is_none(), "a pick repaints");
        host.repaint(Chrome::from_theme(&Theme::default()), 1.0, (1200.0, 800.0));
        host.wheel(-1.0);
        assert_eq!(picked(&host), Some(0));
        host.wheel(1.0);
        assert_eq!(picked(&host), Some(1));
        host.click(5.0, 5.0 + 4000.0);
        assert_eq!(
            picked(&host),
            Some(1),
            "a click off the page changes nothing"
        );
    }

    #[test]
    fn closed_paints_nothing_and_open_paints_under_the_strip() {
        let mut tab = BoardHost::new(None, rusty_board_ui::Flags::default()).expect("font");
        let chrome = Chrome::from_theme(&rusty_term::core::Theme::default());
        tab.repaint(chrome, 1.0, (1200.0, 800.0));
        assert!(tab.painted().is_none());
        tab.open = true;
        tab.repaint(chrome, 2.0, (1200.0, 800.0));
        let (_, at) = tab.painted().expect("painted");
        assert_eq!(at, (16, 120));
    }
}
