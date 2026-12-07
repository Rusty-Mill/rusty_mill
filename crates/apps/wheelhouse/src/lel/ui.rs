//! An attached window's "let em loose" tab (gui-design D103): closed, or
//! open with its controller and last painting. The window routes the
//! strip tab, keys and repaints here, runs each [`Ask`] through the board
//! feed (`lel_feed`) and hands the reply back to [`LelUi::reply`].

use std::any::Any;

use super::act::Button;
use super::feed::{Board, NO_BOARD, Reply};
use super::tab::{Call, Key, Tab};
use super::view::{Painted, paint};
use rusty_term::gui::Chrome;
use rusty_term::gui::Pixmap;
use rusty_term::gui::UiText;
use rusty_term::gui::{Badge, ExternalTab, Poster, TabConfirm, TabKey};

/// The strip above the view and the view's inset from it and the sides (D47).
const STRIP_H: f32 = 52.0;
const INSET: f32 = 8.0;

/// What a painting was made for: colours, DPI scale and window size.
type Look = (Chrome, f32, usize, usize);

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
    /// Decisions the last good read found waiting; kept after the tab is
    /// closed, for the strip chip (D53, D106). Stale until the next read.
    waiting: usize,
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
            waiting: 0,
        })
    }

    pub(crate) fn is_open(&self) -> bool {
        self.tab.is_some()
    }

    /// Decisions the last good read found waiting.
    pub(crate) fn waiting(&self) -> usize {
        self.waiting
    }

    /// Show the tab and read the inbox; opening again keeps what it has
    /// and asks nothing.
    pub(crate) fn open(&mut self) -> Option<Ask> {
        if self.tab.is_some() {
            return None;
        }
        let mut tab = Tab::default();
        let call = tab.key(Key::Refresh);
        self.tab = Some(tab);
        self.painted = None;
        self.ask(call)
    }

    /// Hide the tab. A reply to a call still out is dropped when it comes.
    pub(crate) fn close(&mut self) {
        self.tab = None;
        self.painted = None;
        self.out = None;
    }

    /// The D58 confirm the tab wants shown now.
    pub(crate) fn confirm(&self) -> Option<TabConfirm> {
        let c = self.tab.as_ref()?.confirm()?;
        let label = |b: &Button| match b {
            Button::Cancel => "Cancel",
            Button::Reject => "Reject",
            Button::Accept => "Accept claim",
        };
        Some(TabConfirm {
            title: c.title.clone(),
            body: c.body.to_owned(),
            buttons: c.buttons.iter().map(|b| label(b).to_owned()).collect(),
            lead: c.buttons.iter().position(|b| *b == Button::Accept)?,
        })
    }

    /// The tab key for button `n` of [`Self::confirm`].
    fn pick(&self, n: usize) -> Option<Key> {
        let button = *self.tab.as_ref()?.confirm()?.buttons.get(n)?;
        Some(match button {
            Button::Cancel => Key::Cancel,
            Button::Reject => Key::Reject(None),
            Button::Accept => Key::Confirm,
        })
    }

    /// A key the tab understands: `None` while closed, else the board call
    /// it asks for, if any.
    pub(crate) fn key(&mut self, key: Key) -> Option<Option<Ask>> {
        let tab = self.tab.as_mut()?;
        let call = tab.key(key);
        self.painted = None;
        Some(self.ask(call))
    }

    /// The board's reply to ask `seq`: dropped unless it is the call out.
    /// Returns the next call the tab asks for (a re-read after a decision).
    pub(crate) fn reply(&mut self, seq: u64, reply: Reply) -> Option<Ask> {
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
                            self.waiting = tab.list().items().len();
                        }
                        None
                    }
                    Call::Act(_) => tab.acted(reply.ok, &reply.body),
                }
            }
            (_, out) => {
                self.out = out;
                return None;
            }
        };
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
        let painted = paint(tab, None, (&chrome, scale), &mut self.text, view);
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

/// The tab as the window hosts it: the controller and painting
/// ([`LelUi`]) plus the board its calls go to, each run on a worker thread
/// whose reply comes back as an [`ExternalTab::event`] payload.
pub struct LelHost {
    ui: LelUi,
    board: Option<Board>,
}

impl LelHost {
    /// A closed tab for `board` (`None`: every call fails with
    /// [`NO_BOARD`]); `None` if the interface font is broken.
    pub fn new(board: Option<Board>) -> Option<Self> {
        Some(Self {
            ui: LelUi::new()?,
            board,
        })
    }

    /// Run `ask` on a worker thread. With no board set, the reply is that,
    /// at once, and whatever it asks next runs the same way.
    fn send(&mut self, mut ask: Option<Ask>, poster: &Poster) {
        while let Some(Ask { seq, call }) = ask {
            let Some(board) = self.board.clone() else {
                ask = self.ui.reply(seq, Reply::failed(NO_BOARD));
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
        Some(Badge {
            count: self.ui.waiting(),
            singular: "decision",
            plural: "decisions",
        })
        .filter(|b| b.count > 0)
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
            TabKey::Approve => Key::Approve,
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

    fn event(&mut self, payload: Box<dyn Any + Send>, poster: &Poster) {
        let Ok(reply) = payload.downcast::<(u64, Reply)>() else {
            return;
        };
        let (seq, reply) = *reply;
        let ask = self.ui.reply(seq, reply);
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
        assert_eq!(ui.reply(ask.seq, ok(INBOX)), None);
        assert_eq!(ui.tab.as_ref().map(|t| t.list().items().len()), Some(3));
    }

    #[test]
    fn the_waiting_count_survives_closing_the_tab() {
        let mut ui = LelUi::new().expect("font");
        assert_eq!(ui.waiting(), 0);
        let ask = ui.open().expect("read");
        ui.reply(ask.seq, ok(INBOX));
        assert_eq!(ui.waiting(), 3);
        ui.close();
        assert_eq!(ui.waiting(), 3, "the chip keeps the last read");
        let again = ui.open().expect("read again");
        ui.reply(again.seq, Reply::failed("board down"));
        assert_eq!(ui.waiting(), 3, "a failed read leaves the count alone");
        ui.close();
        let again = ui.open().expect("read again");
        ui.reply(again.seq, ok("not json"));
        assert_eq!(ui.waiting(), 3, "an unreadable body leaves it alone too");
    }

    #[test]
    fn the_chip_shows_only_with_something_waiting() {
        let mut host = LelHost::new(None).expect("font");
        assert_eq!(host.badge(), None);
        host.ui.waiting = 1;
        let badge = host.badge().expect("one waiting");
        assert_eq!(badge.label(), "1 decision waiting");
        host.ui.waiting = 3;
        assert_eq!(
            host.badge().map(|b| b.label()).as_deref(),
            Some("3 decisions waiting")
        );
    }

    #[test]
    fn the_confirm_names_its_buttons_and_picks_answer_the_tab() {
        let mut ui = LelUi::new().expect("font");
        let open = ui.open().expect("read");
        ui.reply(open.seq, ok(include_str!("testdata/lel_inbox.json")));
        assert_eq!(ui.confirm(), None);
        let Some(Some(ask)) = ui.key(Key::Approve) else {
            panic!("approve asks for a dry run");
        };
        let dry = r#"{"dry_run":{"step":{"verb":"claim","args":[]},"response":{"Accepted":"Ok"},"events":[],"then":[]}}"#;
        ui.reply(ask.seq, ok(dry));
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
    fn a_failed_read_shows_why() {
        let mut ui = LelUi::new().expect("font");
        let ask = ui.open().expect("read");
        ui.reply(ask.seq, Reply::failed("No board set"));
        assert_eq!(ui.tab.as_ref().and_then(Tab::note), Some("No board set"));
    }

    #[test]
    fn a_reply_after_close_never_reaches_a_reopened_tab() {
        let mut ui = LelUi::new().expect("font");
        let first = ui.open().expect("read");
        ui.close();
        let second = ui.open().expect("read again");
        assert_ne!(first.seq, second.seq);
        assert_eq!(ui.reply(first.seq, ok(INBOX)), None);
        assert_eq!(ui.tab.as_ref().map(|t| t.list().items().len()), Some(0));
        ui.reply(second.seq, ok(INBOX));
        assert_eq!(ui.tab.as_ref().map(|t| t.list().items().len()), Some(3));
        assert_eq!(ui.reply(second.seq, ok("[]")), None, "answered once");
        assert_eq!(ui.tab.as_ref().map(|t| t.list().items().len()), Some(3));
    }

    #[test]
    fn a_decision_reply_asks_for_a_reread() {
        let mut ui = LelUi::new().expect("font");
        let read = ui.open().expect("read");
        ui.reply(read.seq, ok(INBOX));
        let Some(Some(act)) = ui.key(Key::Approve) else {
            panic!("an approve previews");
        };
        assert!(matches!(act.call, Call::Act(_)));
        let stale = Reply::failed("stale_rev: moved on");
        let again = ui.reply(act.seq, stale).expect("re-read");
        assert_eq!(again.call, Call::Inbox);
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
            ui.reply(ask.seq, ok(INBOX));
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
