//! An attached window's "let em loose" tab (gui-design D103): closed, or
//! open with its controller and last painting. The window routes the
//! strip tab, keys and repaints here, runs each [`Ask`] through the board
//! feed (`lel_feed`) and hands the reply back to [`LelUi::reply`].

use std::any::Any;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use super::act::Button;
use super::bars::{self, Bars};
use super::feed::{Board, NO_BOARD, Reply};
use super::inbox::chip;
use super::poll::Poll;
use super::tab::{Call, Key, Tab};
use super::view::{Painted, paint};
use crate::glass::Raster;
use rusty_board_ui::Flags;
use rusty_term::gui::Chrome;
use rusty_term::gui::Pixmap;
use rusty_term::gui::Rect;
use rusty_term::gui::UiText;
use rusty_term::gui::{Badge, ExternalTab, Poster, TabConfirm, TabKey};

/// The strip above the view and the view's inset from it and the sides (D47).
const STRIP_H: f32 = 52.0;
const INSET: f32 = 8.0;

/// What a painting was made for: colours, DPI scale and window size.
type Look = (Chrome, f32, usize, usize);

/// Whether `key` could send a decision.
fn sends(key: &Key) -> bool {
    !matches!(
        key,
        Key::Up | Key::Down | Key::Cancel | Key::Refresh | Key::Type(_) | Key::Erase
    )
}

/// Decisions the last good inbox read found waiting, shared by every
/// window's tab so a read in one shows in all (D53, D129), and the one
/// schedule their chip reads keep ([`Poll`]).
#[derive(Debug, Clone, Default)]
pub struct Waiting(Arc<(AtomicUsize, Mutex<Poll>)>);

impl Waiting {
    fn get(&self) -> usize {
        self.0.0.load(Ordering::Relaxed)
    }

    fn set(&self, n: usize) {
        self.0.0.store(n, Ordering::Relaxed);
    }

    fn poll<R>(&self, f: impl FnOnce(&mut Poll) -> R) -> R {
        f(&mut self.0.1.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// A board call the window must make, numbered so only its own reply lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) seq: u64,
    pub(crate) call: Call,
}

pub(crate) struct LelUi {
    text: UiText,
    tab: Option<Tab>,
    painted: Option<(Look, Painted)>,
    /// The scale of the last painting, for its place.
    scale: f32,
    /// The call out, if any: a reply to anything else is dropped.
    out: Option<Ask>,
    /// The last number given to an [`Ask`].
    seq: u64,
    /// A decision sent before the tab was hidden, with the tab that sent it: its
    /// answer is settled when it lands, and it is never sent again.
    hidden: Option<(u64, Tab)>,
    /// What that answer said, shown once the inbox is read again.
    landed: Option<String>,
    /// That answer landed while a read that may predate it was out: read again
    /// when it returns, and say `landed` only after that read.
    reread: bool,
    /// The rows shown may predate that answer: no decision is staged on them until a
    /// read that started after it succeeds (an explicit Refresh is always allowed).
    stale: bool,
    /// For the strip chip; kept after the tab is closed.
    waiting: Waiting,
    /// The glass bars; `None` is the plain tab.
    bars: Option<Bars>,
}

impl LelUi {
    /// A closed tab; `None` if the interface font is broken.
    pub(crate) fn new() -> Option<Self> {
        Some(Self {
            text: UiText::embedded()?,
            tab: None,
            painted: None,
            scale: 1.0,
            out: None,
            seq: 0,
            hidden: None,
            landed: None,
            reread: false,
            stale: false,
            waiting: Waiting::default(),
            bars: None,
        })
    }

    pub(crate) fn is_open(&self) -> bool {
        self.tab.is_some()
    }

    /// Decisions the last good read found waiting.
    pub(crate) fn waiting(&self) -> usize {
        self.waiting.get()
    }

    /// Whether this tab's call out is the chip's read.
    fn peeking(&self) -> bool {
        self.tab.is_none() && self.out.is_some()
    }

    /// Read the inbox for the chip alone when the process's schedule says
    /// so (D129, rusty_term D661), and when to look again. Never while
    /// this tab shows: it reads for itself.
    pub(crate) fn tick(&mut self, now: Instant) -> (Option<Ask>, Option<Instant>) {
        if self.tab.is_some() {
            return (None, None);
        }
        let go = self.out.is_none() && self.waiting.poll(|p| p.start(now));
        let ask = if go {
            self.ask(Some(Call::Inbox))
        } else {
            None
        };
        (ask, self.waiting.poll(|p| p.due(now)))
    }

    /// Show the tab and read the inbox; opening again keeps what it has
    /// and asks nothing.
    pub(crate) fn open(&mut self) -> Option<Ask> {
        if self.tab.is_some() {
            return None;
        }
        if self.peeking() {
            self.waiting.poll(Poll::abandon);
        }
        let mut tab = Tab::default();
        let call = tab.key(Key::Refresh);
        // This read starts after any settlement so far: none is owed for it.
        self.reread = false;
        self.stale = false;
        self.tab = Some(tab);
        self.painted = None;
        self.ask(call)
    }

    /// Hide the tab. A reply to a read still out is dropped when it comes; a
    /// decision already sent is kept, and its answer is shown on the next open.
    pub(crate) fn close(&mut self) {
        let Some(tab) = self.tab.take() else {
            return;
        };
        self.painted = None;
        self.reread = false;
        self.stale = false;
        if let Some(Ask {
            seq,
            call: Call::Act(_),
        }) = self.out.take()
        {
            self.hidden = Some((seq, tab));
        }
        if let Some(bars) = &mut self.bars {
            bars.clear();
        }
    }

    /// The popover the tab wants shown now: the D58 confirm, or the same
    /// shape for a reversible Approve, a Choose and the pick of a candidate.
    pub(crate) fn confirm(&self) -> Option<TabConfirm> {
        let p = self.tab.as_ref()?.panel()?;
        Some(TabConfirm {
            title: p.title,
            body: p.body.to_owned(),
            buttons: p.buttons.into_iter().map(|(_, label)| label).collect(),
            lead: p.lead,
        })
    }

    /// The tab key for button `n` of [`Self::confirm`].
    fn pick(&self, n: usize) -> Option<Key> {
        let tab = self.tab.as_ref()?;
        let (button, _) = tab.panel()?.buttons.get(n)?.clone();
        Some(match button {
            Button::Cancel => Key::Cancel,
            Button::Reject => Key::Reject(None),
            Button::Accept | Button::Approve => Key::Confirm,
            Button::Choose(_) if tab.reviewing() => Key::Confirm,
            Button::Choose(id) => Key::Choose(id),
        })
    }

    /// Whether the tab takes typed text (a whole-task Reject's reason).
    pub(crate) fn captures_text(&self) -> bool {
        self.tab.as_ref().is_some_and(Tab::captures_text)
    }

    /// A key the tab understands: `None` while closed, else the board call
    /// it asks for, if any.
    pub(crate) fn key(&mut self, key: Key) -> Option<Option<Ask>> {
        let tab = self.tab.as_mut()?;
        if self.hidden.is_some() && sends(&key) {
            tab.tell("Waiting for the board's answer to your earlier decision.".into());
            self.painted = None;
            return Some(None);
        }
        if self.stale && sends(&key) {
            tab.tell(
                "This list may be out of date: press R to read the inbox again before deciding."
                    .into(),
            );
            self.painted = None;
            return Some(None);
        }
        let call = tab.key(key);
        self.painted = None;
        Some(self.ask(call))
    }

    /// The board's reply at `now` to ask `seq`: dropped unless it is the
    /// call out. Returns the next call the tab asks for (a re-read after a
    /// decision).
    pub(crate) fn reply(&mut self, now: Instant, seq: u64, reply: Reply) -> Option<Ask> {
        if matches!(&self.hidden, Some((s, _)) if *s == seq) {
            return self.settle_hidden(reply);
        }
        let call = match (&mut self.tab, self.out.take()) {
            (Some(tab), Some(out)) if out.seq == seq => {
                self.painted = None;
                match out.call {
                    Call::Inbox => {
                        tab.loaded(if reply.ok {
                            Ok(&reply.body)
                        } else {
                            Err(&reply.body)
                        });
                        // `loaded` leaves a note when the body was refused, even after
                        // a clean exit: keep the last good count then.
                        if reply.ok && tab.note().is_none() {
                            self.waiting.set(tab.list().items().len());
                        }
                        if std::mem::take(&mut self.reread) {
                            // This read may predate the answer: read once more first.
                            tab.key(Key::Refresh)
                        } else {
                            // A good read that started after the answer: trust the rows.
                            self.stale &= !(reply.ok && tab.note().is_none());
                            if let Some(said) = self.landed.take() {
                                tab.tell(match tab.note() {
                                    Some(note) => format!("{said} · {note}"),
                                    None => said,
                                });
                            }
                            None
                        }
                    }
                    Call::Act(_) => tab.acted(reply.ok, &reply.body),
                }
            }
            // A peek while closed: the count alone; a bad read keeps the last.
            (None, Some(out)) if out.seq == seq => {
                let rows = reply.ok.then(|| super::parse(&reply.body).ok()).flatten();
                if let Some(rows) = &rows {
                    self.waiting.set(rows.len());
                }
                self.waiting.poll(|p| p.done(now, rows.is_some()));
                None
            }
            (_, out) => {
                self.out = out;
                return None;
            }
        };
        self.ask(call)
    }

    /// The answer to the decision sent before the tab was hidden. Said when the
    /// inbox is read again: at once if the tab is shown, else at the next open.
    fn settle_hidden(&mut self, reply: Reply) -> Option<Ask> {
        let (_, old) = self.hidden.take()?;
        self.landed = Some(old.landed(reply.ok, &reply.body));
        let tab = self.tab.as_mut()?;
        self.painted = None;
        let call = tab.key(Key::Refresh);
        // A read is already out and may predate the answer: owe one after it.
        let reading = matches!(
            &self.out,
            Some(Ask {
                call: Call::Inbox,
                ..
            })
        );
        self.reread = call.is_none() && reading;
        self.stale = true;
        self.ask(call)
    }

    fn ask(&mut self, call: Option<Call>) -> Option<Ask> {
        let call = call?;
        self.seq += 1;
        let ask = Ask {
            seq: self.seq,
            call,
        };
        self.out = Some(ask.clone());
        Some(ask)
    }

    /// Paint for `chrome` at `scale` in a window `view` px wide and high,
    /// unless the last painting is that.
    pub(crate) fn repaint(&mut self, chrome: Chrome, scale: f32, view: (f32, f32)) {
        let Some(tab) = &self.tab else {
            return;
        };
        let look = (chrome, scale, view.0 as usize, view.1 as usize);
        if matches!(&self.painted, Some((l, _)) if *l == look) {
            return;
        }
        self.scale = scale;
        let mut draw = self.bars.as_mut().map(|b| {
            move |out: &mut Pixmap, r: Rect, font: &mut UiText| {
                b.lay(out, (&chrome, scale), r, font);
            }
        });
        let painted = paint(
            tab,
            None,
            (&chrome, scale),
            &mut self.text,
            view,
            draw.as_mut().map(|d| d as &mut bars::Draw<'_>),
        );
        self.painted = Some((look, painted));
    }

    /// The last painting and its place, while open.
    pub(crate) fn painted(&self) -> Option<(&Pixmap, (usize, usize))> {
        let (_, painted) = self.painted.as_ref()?;
        let at = (
            (INSET * self.scale).round() as usize,
            ((STRIP_H + INSET) * self.scale).round() as usize,
        );
        Some((&painted.pixmap, at))
    }
}

impl Drop for LelUi {
    /// A window going: its chip read will never answer.
    fn drop(&mut self) {
        if self.peeking() {
            self.waiting.poll(Poll::abandon);
        }
    }
}

/// The tab as the window hosts it: the controller and painting
/// ([`LelUi`]) plus the board its calls go to, each run on a worker thread
/// whose reply comes back as an [`ExternalTab::event`] payload.
pub struct LelHost {
    ui: LelUi,
    board: Option<Board>,
}

impl LelHost {
    /// A closed tab for `board` (`None`: every call fails with
    /// [`NO_BOARD`]) whose chip shows `waiting`, shared with the other
    /// windows' tabs; `None` if the interface font is broken.
    pub fn new(board: Option<Board>, waiting: Waiting, glass: Flags) -> Option<Self> {
        let mut ui = LelUi::new()?;
        ui.waiting = waiting;
        ui.bars = Bars::new(Raster::new("let em loose", glass));
        Some(Self { ui, board })
    }

    /// Run `ask` on a worker thread. With no board set, the reply is that,
    /// at once, and whatever it asks next runs the same way.
    fn send(&mut self, mut ask: Option<Ask>, poster: &Poster) {
        while let Some(Ask { seq, call }) = ask {
            let Some(board) = self.board.clone() else {
                ask = self.ui.reply(Instant::now(), seq, Reply::failed(NO_BOARD));
                continue;
            };
            let poster = poster.clone();
            std::thread::spawn(move || poster.post(Box::new((seq, board.run(&call)))));
            return;
        }
    }
}

impl ExternalTab for LelHost {
    fn title(&self) -> &'static str {
        "let em loose"
    }

    fn badge(&self) -> Option<Badge> {
        let count = self.ui.waiting();
        (count > 0).then(|| Badge {
            count,
            label: chip(count),
        })
    }

    fn start(&mut self, poster: &Poster) {
        self.tick(Instant::now(), poster);
    }

    /// The chip's read when due, only with a board set (rusty_term D661).
    fn tick(&mut self, now: Instant, poster: &Poster) -> Option<Instant> {
        self.board.as_ref()?;
        let (ask, next) = self.ui.tick(now);
        self.send(ask, poster);
        next
    }

    fn is_open(&self) -> bool {
        self.ui.is_open()
    }

    fn open(&mut self, poster: &Poster) {
        let ask = self.ui.open();
        self.send(ask, poster);
    }

    fn close(&mut self) {
        self.ui.close();
    }

    fn key(&mut self, key: TabKey, poster: &Poster) {
        let key = match key {
            TabKey::Up => Key::Up,
            TabKey::Down => Key::Down,
            // A, never Enter: the popover (Esc is its Cancel) shows what it will do.
            TabKey::Approve => Key::Decide,
            // Enter opens things in other tabs; here it must never approve. It
            // only sends the typed reason of a whole-task Reject.
            TabKey::Enter if self.ui.captures_text() => Key::Submit,
            TabKey::Enter => return,
            // R re-reads the inbox; the tab ignores it while a call is out.
            TabKey::Refresh => Key::Refresh,
            // The Mill Board tab's keys; the inbox has no use for them.
            TabKey::Left | TabKey::Right | TabKey::Cycle => return,
            // Only sent while the reason is being typed.
            TabKey::Backspace => Key::Erase,
            TabKey::Escape => Key::Cancel,
            TabKey::Pick(n) => match self.ui.pick(n) {
                Some(key) => key,
                None => return,
            },
        };
        if let Some(ask) = self.ui.key(key) {
            self.send(ask, poster);
        }
    }

    fn confirm(&self) -> Option<TabConfirm> {
        self.ui.confirm()
    }

    fn captures_text(&self) -> bool {
        self.ui.captures_text()
    }

    fn text(&mut self, text: &str, poster: &Poster) {
        if self.ui.captures_text()
            && let Some(ask) = self.ui.key(Key::Type(text.to_owned())).flatten()
        {
            self.send(Some(ask), poster);
        }
    }

    fn event(&mut self, payload: Box<dyn Any + Send>, poster: &Poster) {
        let Ok(reply) = payload.downcast::<(u64, Reply)>() else {
            return;
        };
        let (seq, reply) = *reply;
        let ask = self.ui.reply(Instant::now(), seq, reply);
        self.send(ask, poster);
    }

    fn repaint(&mut self, chrome: Chrome, scale: f32, view: (f32, f32)) {
        self.ui.repaint(chrome, scale, view);
    }

    fn painted(&self) -> Option<(&Pixmap, (usize, usize))> {
        self.ui.painted()
    }
}

#[cfg(test)]
mod tests {
    use super::super::poll::EVERY;
    use super::*;
    use rusty_term::core::Theme;

    fn chrome() -> Chrome {
        Chrome::from_theme(&Theme::default())
    }

    #[test]
    fn closed_paints_nothing() {
        let mut ui = LelUi::new().expect("font");
        ui.repaint(chrome(), 1.0, (1400.0, 900.0));
        assert!(!ui.is_open() && ui.painted().is_none());
    }

    #[test]
    fn open_paints_under_the_strip_and_close_drops_it() {
        let mut ui = LelUi::new().expect("font");
        ui.open();
        ui.repaint(chrome(), 2.0, (1400.0, 900.0));
        let (_, at) = ui.painted().expect("painted");
        assert_eq!(at, (16, 120));
        ui.close();
        assert!(ui.painted().is_none());
    }

    const INBOX: &str = include_str!("testdata/lel_inbox.json");

    fn ok(body: &str) -> Reply {
        Reply {
            ok: true,
            body: body.to_owned(),
        }
    }

    #[test]
    fn stepping_needs_the_tab_open() {
        let mut ui = LelUi::new().expect("font");
        assert_eq!(ui.key(Key::Down), None);
        ui.open();
        assert_eq!(ui.key(Key::Down), Some(None));
    }

    #[test]
    fn opening_reads_the_inbox_once() {
        let mut ui = LelUi::new().expect("font");
        let ask = ui.open().expect("a read on open");
        assert_eq!(ask.call, Call::Inbox);
        assert_eq!(ui.open(), None, "already open: nothing more to ask");
        assert_eq!(ui.reply(Instant::now(), ask.seq, ok(INBOX)), None);
        assert_eq!(ui.tab.as_ref().map(|t| t.list().items().len()), Some(3));
    }

    #[test]
    fn refresh_reads_an_open_inbox_once_and_waits_out_a_pending_call() {
        let mut ui = LelUi::new().expect("font");
        let open = ui.open().expect("read");
        assert_eq!(ui.key(Key::Refresh), Some(None), "the open read is pending");
        ui.reply(Instant::now(), open.seq, ok(INBOX));
        let Some(Some(ask)) = ui.key(Key::Refresh) else {
            panic!("R reads the open inbox");
        };
        assert_eq!(ask.call, Call::Inbox);
        assert_eq!(ui.key(Key::Refresh), Some(None), "once: the read is out");
        ui.reply(Instant::now(), ask.seq, ok(INBOX));
        let Some(Some(dry)) = ui.key(Key::Approve) else {
            panic!("approve asks for a dry run");
        };
        assert_eq!(ui.key(Key::Refresh), Some(None), "a preview is pending");
        assert_eq!(ui.out.as_ref().map(|o| o.seq), Some(dry.seq));
    }

    #[test]
    fn the_waiting_count_survives_closing_the_tab() {
        let mut ui = LelUi::new().expect("font");
        assert_eq!(ui.waiting(), 0);
        let ask = ui.open().expect("read");
        ui.reply(Instant::now(), ask.seq, ok(INBOX));
        assert_eq!(ui.waiting(), 3);
        ui.close();
        assert_eq!(ui.waiting(), 3, "the chip keeps the last read");
        let again = ui.open().expect("read again");
        ui.reply(Instant::now(), again.seq, Reply::failed("board down"));
        assert_eq!(ui.waiting(), 3, "a failed read leaves the count alone");
        ui.close();
        let again = ui.open().expect("read again");
        ui.reply(Instant::now(), again.seq, ok("not json"));
        assert_eq!(ui.waiting(), 3, "an unreadable body leaves it alone too");
    }

    #[test]
    fn the_chip_shows_only_with_something_waiting() {
        let host = LelHost::new(None, Waiting::default(), Flags::default()).expect("font");
        assert_eq!(host.badge(), None);
        host.ui.waiting.set(1);
        let badge = host.badge().expect("one waiting");
        assert_eq!(badge.label, "1 decision waiting");
        host.ui.waiting.set(3);
        assert_eq!(
            host.badge().map(|b| b.label).as_deref(),
            Some("3 decisions waiting")
        );
    }

    #[test]
    fn the_confirm_names_its_buttons_and_picks_answer_the_tab() {
        let mut ui = LelUi::new().expect("font");
        let open = ui.open().expect("read");
        ui.reply(
            Instant::now(),
            open.seq,
            ok(include_str!("testdata/lel_inbox.json")),
        );
        assert_eq!(ui.confirm(), None);
        let Some(Some(ask)) = ui.key(Key::Approve) else {
            panic!("approve asks for a dry run");
        };
        let dry = r#"{"dry_run":{"step":{"verb":"claim","args":[]},"response":{"Accepted":"Ok"},"events":[],"then":[]}}"#;
        ui.reply(Instant::now(), ask.seq, ok(dry));
        let c = ui.confirm().expect("D58 confirm");
        assert_eq!(c.buttons, ["Cancel", "Reject", "Accept claim"]);
        assert_eq!(c.lead, 2);
        assert_eq!(ui.pick(0), Some(Key::Cancel));
        assert_eq!(ui.pick(1), Some(Key::Reject(None)));
        assert_eq!(ui.pick(2), Some(Key::Confirm));
        assert_eq!(ui.pick(3), None);
        assert_eq!(ui.key(Key::Cancel), Some(None));
        assert_eq!(ui.confirm(), None);
    }

    #[test]
    fn a_taste_call_pops_the_pick_and_a_button_chooses() {
        let mut ui = LelUi::new().expect("font");
        let open = ui.open().expect("read");
        ui.reply(Instant::now(), open.seq, ok(INBOX));
        ui.key(Key::Down);
        assert_eq!(ui.key(Key::Decide), Some(None), "no call before the pick");
        let c = ui.confirm().expect("the pick");
        assert_eq!(c.buttons[0], "Cancel");
        assert_eq!(c.buttons[1], "Choose Two columns");
        assert_eq!(c.lead, 1);
        assert_eq!(ui.pick(1), Some(Key::Choose(21)));
        assert_eq!(ui.pick(3), Some(Key::Reject(None)));
        assert_eq!(ui.pick(0), Some(Key::Cancel));
        assert_eq!(ui.key(Key::Cancel), Some(None));
        assert_eq!(ui.confirm(), None, "leaving closes the pick");
        assert!(!ui.captures_text());
    }

    #[test]
    fn a_window_reads_the_inbox_for_its_chip_without_opening_the_tab() {
        let t0 = Instant::now();
        let mut ui = LelUi::new().expect("font");
        let (Some(ask), None) = ui.tick(t0) else {
            panic!("a read at start, and the reply wakes the loop");
        };
        assert_eq!(ask.call, Call::Inbox);
        assert_eq!(ui.tick(t0), (None, None), "one read out at a time");
        assert_eq!(ui.reply(t0, ask.seq, ok(INBOX)), None);
        assert!(!ui.is_open(), "the tab stays closed");
        assert_eq!(ui.waiting(), 3);
        assert_eq!(ui.tick(t0), (None, Some(t0 + EVERY)), "next in 60 s");
        let again = ui.tick(t0 + EVERY).0.expect("read again");
        ui.reply(t0 + EVERY, again.seq, ok("not json"));
        assert_eq!(ui.waiting(), 3, "an unreadable body keeps the count");
        let t1 = t0 + EVERY * 3;
        assert_eq!(ui.tick(t0 + EVERY).1, Some(t1), "and backs off");
        let again = ui.tick(t1).0.expect("read again");
        ui.reply(t1, again.seq, Reply::failed("board down"));
        assert_eq!(ui.waiting(), 3, "so does a failed read");
    }

    #[test]
    fn opening_the_tab_supersedes_a_peek() {
        let t0 = Instant::now();
        let mut ui = LelUi::new().expect("font");
        let peek = ui.tick(t0).0.expect("a read at start");
        let read = ui.open().expect("the tab's own read");
        assert_eq!(ui.tick(t0), (None, None), "open: the tab reads for itself");
        assert_eq!(ui.reply(t0, peek.seq, ok(INBOX)), None);
        assert_eq!(ui.waiting(), 0, "the peek's reply is dropped");
        ui.reply(t0, read.seq, ok(INBOX));
        assert_eq!(ui.waiting(), 3);
        ui.close();
        assert!(ui.tick(t0).0.is_some(), "closed: the chip reads again");
    }

    #[test]
    fn a_second_window_shows_the_chip_without_opening_its_tab() {
        let t0 = Instant::now();
        let waiting = Waiting::default();
        let mut first = LelHost::new(None, waiting.clone(), Flags::default()).expect("font");
        let mut second = LelHost::new(None, waiting, Flags::default()).expect("font");
        assert_eq!(second.badge(), None);
        let ask = first.ui.tick(t0).0.expect("first window's start read");
        assert_eq!(second.ui.tick(t0), (None, None), "one read per process");
        first.ui.reply(t0, ask.seq, ok(INBOX));
        assert!(!second.is_open());
        assert_eq!(
            second.badge().map(|b| (b.count, b.label)),
            Some((3, "3 decisions waiting".to_owned()))
        );
        assert_eq!(second.ui.tick(t0).1, Some(t0 + EVERY), "one schedule");
    }

    #[test]
    fn a_window_showing_its_tab_skips_the_chip_read() {
        let t0 = Instant::now();
        let waiting = Waiting::default();
        let mut first = LelUi::new().expect("font");
        first.waiting = waiting.clone();
        let mut second = LelUi::new().expect("font");
        second.waiting = waiting;
        first.open();
        assert_eq!(first.tick(t0), (None, None), "its tab reads for itself");
        assert!(second.tick(t0).0.is_some(), "a window without it reads");
    }

    #[test]
    fn a_window_going_frees_its_read() {
        let t0 = Instant::now();
        let waiting = Waiting::default();
        let mut first = LelUi::new().expect("font");
        first.waiting = waiting.clone();
        let mut second = LelUi::new().expect("font");
        second.waiting = waiting;
        assert!(first.tick(t0).0.is_some());
        drop(first);
        assert!(second.tick(t0).0.is_some(), "the next window reads");
    }

    #[test]
    fn a_failed_read_shows_why() {
        let mut ui = LelUi::new().expect("font");
        let ask = ui.open().expect("read");
        ui.reply(Instant::now(), ask.seq, Reply::failed("No board set"));
        assert_eq!(ui.tab.as_ref().and_then(Tab::note), Some("No board set"));
    }

    #[test]
    fn a_reply_after_close_never_reaches_a_reopened_tab() {
        let mut ui = LelUi::new().expect("font");
        let first = ui.open().expect("read");
        ui.close();
        let second = ui.open().expect("read again");
        assert_ne!(first.seq, second.seq);
        assert_eq!(ui.reply(Instant::now(), first.seq, ok(INBOX)), None);
        assert_eq!(ui.tab.as_ref().map(|t| t.list().items().len()), Some(0));
        ui.reply(Instant::now(), second.seq, ok(INBOX));
        assert_eq!(ui.tab.as_ref().map(|t| t.list().items().len()), Some(3));
        assert_eq!(
            ui.reply(Instant::now(), second.seq, ok("[]")),
            None,
            "answered once"
        );
        assert_eq!(ui.tab.as_ref().map(|t| t.list().items().len()), Some(3));
    }

    #[test]
    fn a_decision_reply_asks_for_a_reread() {
        let mut ui = LelUi::new().expect("font");
        let read = ui.open().expect("read");
        ui.reply(Instant::now(), read.seq, ok(INBOX));
        let Some(Some(act)) = ui.key(Key::Approve) else {
            panic!("an approve previews");
        };
        assert!(matches!(act.call, Call::Act(_)));
        let stale = Reply::failed("stale_rev: moved on");
        let again = ui.reply(Instant::now(), act.seq, stale).expect("re-read");
        assert_eq!(again.call, Call::Inbox);
    }

    const DRY: &str = r#"{"dry_run":{"step":{"verb":"claim","args":[]},"response":{"Accepted":"Ok"},"events":[],"then":[]}}"#;
    const DONE: &str = r#"{"outcome":"Done"}"#;

    /// An approve sent for real (its preview confirmed), the tab then hidden.
    fn approve_out_then_hidden() -> (LelUi, Ask) {
        let mut ui = LelUi::new().expect("font");
        let read = ui.open().expect("read");
        ui.reply(Instant::now(), read.seq, ok(INBOX));
        let Some(Some(dry)) = ui.key(Key::Approve) else {
            panic!("an approve previews");
        };
        assert_eq!(ui.reply(Instant::now(), dry.seq, ok(DRY)), None);
        let Some(Some(sent)) = ui.key(Key::Confirm) else {
            panic!("the confirm sends");
        };
        ui.close();
        (ui, sent)
    }

    #[test]
    fn a_decision_answered_while_hidden_is_said_after_the_reopen_read() {
        let (mut ui, sent) = approve_out_then_hidden();
        assert_eq!(
            ui.reply(Instant::now(), sent.seq, ok(DONE)),
            None,
            "hidden: no call"
        );
        let read = ui.open().expect("opening reads afresh");
        assert_eq!(read.call, Call::Inbox);
        ui.reply(Instant::now(), read.seq, ok(INBOX));
        assert_eq!(
            ui.tab.as_ref().and_then(Tab::note),
            Some("Decision sent."),
            "the re-read does not wipe it"
        );
    }

    #[test]
    fn a_hidden_answer_is_unknown_unless_the_board_said_it_did_not_apply() {
        let refused = r#"{"outcome":{"Refused":{"code":"Nope","detail":"no"}}}"#;
        let cases = [
            (ok(DONE), "Decision sent."),
            (
                Reply::failed("inbox_act: HTTP 403: no"),
                "Not sent: inbox_act: HTTP 403: no",
            ),
            (
                Reply::failed("inbox_act: HTTP 409: stale_rev: moved"),
                "Not sent: inbox_act: HTTP 409: stale_rev: moved",
            ),
            (ok(refused), "Not sent: Nope: no"),
        ];
        for (reply, want) in cases {
            let (mut ui, sent) = approve_out_then_hidden();
            ui.reply(Instant::now(), sent.seq, reply);
            let read = ui.open().expect("read");
            ui.reply(Instant::now(), read.seq, ok(INBOX));
            assert_eq!(ui.tab.as_ref().and_then(Tab::note), Some(want));
        }
        for reply in [
            Reply::failed("The board did not answer within 40 s"),
            Reply::failed("inbox_act: HTTP 502: bad gateway"),
            ok("not json"),
            ok(r#"{"outcome":"Maybe"}"#),
        ] {
            let (mut ui, sent) = approve_out_then_hidden();
            ui.reply(Instant::now(), sent.seq, reply.clone());
            let read = ui.open().expect("read");
            ui.reply(Instant::now(), read.seq, ok(INBOX));
            let note = ui.tab.as_ref().and_then(Tab::note).unwrap_or_default();
            assert!(note.contains("nknown"), "{reply:?}: {note}");
            assert!(
                note.ends_with("Check the inbox before deciding again."),
                "{note}"
            );
        }
    }

    #[test]
    fn each_hidden_answer_is_kept_once_and_nothing_is_resent() {
        let answers = [
            ok(DONE),
            Reply::failed("inbox_act: HTTP 403: no"),
            Reply::failed("The board did not answer within 40 s"),
            ok("not json"),
        ];
        for reply in answers {
            let (mut ui, sent) = approve_out_then_hidden();
            assert_eq!(
                ui.reply(Instant::now(), sent.seq, reply.clone()),
                None,
                "hidden: no call"
            );
            assert_eq!(
                ui.reply(Instant::now(), sent.seq, reply),
                None,
                "a duplicate reply is dropped"
            );
            let read = ui.open().expect("opening reads afresh");
            assert_eq!(read.call, Call::Inbox);
            ui.reply(Instant::now(), read.seq, ok(INBOX));
            assert!(
                ui.tab.as_ref().and_then(Tab::note).is_some(),
                "one outcome shown"
            );
            assert!(ui.landed.is_none() && ui.hidden.is_none(), "kept once");
        }
    }

    #[test]
    fn a_decision_is_never_sent_again_while_its_answer_is_out() {
        let (mut ui, sent) = approve_out_then_hidden();
        let read = ui.open().expect("read");
        ui.reply(Instant::now(), read.seq, ok(INBOX));
        assert_eq!(ui.key(Key::Approve), Some(None), "swallowed, nothing sent");
        assert_eq!(ui.key(Key::Confirm), Some(None));
        // The answer lands while the tab is shown: said, and the inbox is read again.
        let again = ui
            .reply(Instant::now(), sent.seq, ok(DONE))
            .expect("re-read");
        assert_eq!(again.call, Call::Inbox);
        ui.reply(Instant::now(), again.seq, ok(INBOX));
        assert_eq!(ui.tab.as_ref().and_then(Tab::note), Some("Decision sent."));
        assert!(matches!(ui.key(Key::Approve), Some(Some(_))), "free again");
    }

    #[test]
    fn an_answer_landing_during_the_reopen_read_is_said_only_after_a_newer_read() {
        let (mut ui, sent) = approve_out_then_hidden();
        let r1 = ui.open().expect("the reopen read");
        assert_eq!(
            ui.reply(Instant::now(), sent.seq, ok(DONE)),
            None,
            "reading: nothing to ask yet"
        );
        // The reopen read may predate the decision: it is not the last word.
        let r2 = ui
            .reply(Instant::now(), r1.seq, ok(INBOX))
            .expect("read again");
        assert_eq!(r2.call, Call::Inbox);
        assert_eq!(
            ui.tab.as_ref().and_then(Tab::note),
            None,
            "not said on the old snapshot"
        );
        assert_eq!(
            ui.reply(Instant::now(), r2.seq, ok(INBOX)),
            None,
            "read once more, not again"
        );
        assert_eq!(ui.tab.as_ref().and_then(Tab::note), Some("Decision sent."));
        assert!(!ui.reread && ui.landed.is_none());
    }

    #[test]
    fn a_reopen_after_the_answer_landed_mid_read_reads_once_not_twice() {
        let (mut ui, sent) = approve_out_then_hidden();
        let r1 = ui.open().expect("the reopen read");
        assert_eq!(ui.reply(Instant::now(), sent.seq, ok(DONE)), None);
        ui.close();
        let r2 = ui.open().expect("a read that starts after the settlement");
        assert_ne!(r1.seq, r2.seq);
        assert_eq!(
            ui.reply(Instant::now(), r1.seq, ok(INBOX)),
            None,
            "the old read is dropped"
        );
        assert_eq!(
            ui.reply(Instant::now(), r2.seq, ok(INBOX)),
            None,
            "this one is enough"
        );
        assert_eq!(ui.tab.as_ref().and_then(Tab::note), Some("Decision sent."));
    }

    #[test]
    fn a_failed_reopen_read_still_leads_to_one_post_settlement_read() {
        let (mut ui, sent) = approve_out_then_hidden();
        let r1 = ui.open().expect("the reopen read");
        ui.reply(
            Instant::now(),
            sent.seq,
            Reply::failed("The board did not answer within 40 s"),
        );
        let r2 = ui
            .reply(Instant::now(), r1.seq, Reply::failed("HTTP 500"))
            .expect("read again");
        assert_eq!(r2.call, Call::Inbox);
        ui.reply(Instant::now(), r2.seq, ok(INBOX));
        let note = ui.tab.as_ref().and_then(Tab::note).unwrap_or_default();
        assert!(
            note.contains("nknown") && note.ends_with("before deciding again."),
            "{note}"
        );
    }

    #[test]
    fn a_refusal_landing_mid_read_is_said_after_the_newer_read_and_never_resent() {
        let (mut ui, sent) = approve_out_then_hidden();
        let r1 = ui.open().expect("the reopen read");
        ui.reply(
            Instant::now(),
            sent.seq,
            Reply::failed("inbox_act: HTTP 403: no"),
        );
        assert_eq!(
            ui.key(Key::Approve),
            Some(None),
            "reading: keys wait, nothing sent"
        );
        let r2 = ui
            .reply(Instant::now(), r1.seq, ok(INBOX))
            .expect("read again");
        assert_eq!(
            ui.key(Key::Approve),
            Some(None),
            "the old snapshot authorizes nothing"
        );
        ui.reply(Instant::now(), r2.seq, ok(INBOX));
        assert_eq!(
            ui.tab.as_ref().and_then(Tab::note),
            Some("Not sent: inbox_act: HTTP 403: no")
        );
    }

    #[test]
    fn a_failed_post_settlement_read_leaves_the_old_rows_non_actionable_until_a_good_refresh() {
        for bad in [Reply::failed("HTTP 500"), ok("not json")] {
            let (mut ui, sent) = approve_out_then_hidden();
            let r1 = ui.open().expect("the reopen read");
            ui.reply(
                Instant::now(),
                sent.seq,
                Reply::failed("The board did not answer within 40 s"),
            );
            let r2 = ui
                .reply(Instant::now(), r1.seq, ok(INBOX))
                .expect("read again");
            assert_eq!(
                ui.reply(Instant::now(), r2.seq, bad),
                None,
                "no automatic retry"
            );
            // The pre-settlement rows are still shown but stage nothing.
            assert_eq!(ui.tab.as_ref().map(|t| t.list().items().len()), Some(3));
            for key in [Key::Approve, Key::Decide, Key::Reject(None)] {
                assert_eq!(ui.key(key), Some(None), "no preview is staged");
            }
            // An explicit refresh reads again, and a good one lifts the block.
            let r3 = ui.key(Key::Refresh).expect("open").expect("read");
            ui.reply(Instant::now(), r3.seq, ok(INBOX));
            assert!(
                matches!(ui.key(Key::Approve), Some(Some(_))),
                "trusted again"
            );
        }
    }

    #[test]
    fn a_dry_run_answered_while_hidden_sends_nothing_and_says_so() {
        let mut ui = LelUi::new().expect("font");
        let read = ui.open().expect("read");
        ui.reply(Instant::now(), read.seq, ok(INBOX));
        let Some(Some(dry)) = ui.key(Key::Approve) else {
            panic!("an approve previews");
        };
        ui.close();
        assert_eq!(
            ui.reply(Instant::now(), dry.seq, ok(DRY)),
            None,
            "no real call"
        );
        let read = ui.open().expect("read");
        ui.reply(Instant::now(), read.seq, ok(INBOX));
        assert!(
            ui.tab
                .as_ref()
                .and_then(Tab::note)
                .is_some_and(|n| n.starts_with("Nothing sent"))
        );
    }

    /// Writes dark and light PPMs of the open tab's page to `$LEL_SHOTS` for a
    /// look by eye: `LEL_SHOTS=/tmp/x cargo test -p wheelhouse lel_shots -- --ignored`.
    #[test]
    #[ignore = "writes files for a look by eye"]
    fn lel_shots() {
        let dir = std::env::var("LEL_SHOTS").expect("LEL_SHOTS");
        let light = Theme {
            fg: 0x0022_2222,
            bg: 0x00FA_F8F3,
            ..Theme::default()
        };
        for (name, theme) in [("dark", Theme::default()), ("light", light)] {
            let (w, h) = (1400usize, 900usize);
            let chrome = Chrome::from_theme(&theme);
            let mut ui = LelUi::new().expect("font");
            let ask = ui.open().expect("read");
            ui.reply(Instant::now(), ask.seq, ok(INBOX));
            ui.repaint(chrome, 1.0, (w as f32, h as f32));
            let (view, at) = ui.painted().expect("painted");
            let mut win = vec![chrome.base; w * h];
            for y in 0..view.height {
                for x in 0..view.width {
                    let px = view.pixels()[y * view.width + x];
                    if px != 0 {
                        win[(y + at.1) * w + x + at.0] = px & 0x00FF_FFFF;
                    }
                }
            }
            let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
            for p in win {
                ppm.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
            std::fs::write(format!("{dir}/lel-{name}.ppm"), ppm).expect("write");
        }
    }
}
