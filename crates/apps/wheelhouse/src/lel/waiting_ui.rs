//! The "waiting on you" tab as the window hosts it (card #1871, slice 2b,
//! gui-design D1260): a second strip tab beside "let em loose", plain rows.
//!
//! [`WaitingHost`] runs each [`Ask`] of the pure [`View`] through the board
//! client on a worker thread and hands the reply back; it paints the three
//! groups with their empty notes, "Reading the board" while nothing has been
//! read, and, after a failed refresh, the reason above the last good pane.
//! Up and Down move the selection, R reads again, A on a Choose row opens the
//! dismiss confirm ([`Dismiss`]); every other key does nothing here. The only
//! writes are the two of that flow.

use std::any::Any;

use super::dismiss::{Call as DismissCall, Dismiss, Step};
use super::feed::{Board, NO_BOARD, Reply};
use super::view::{HEAD_H, ICON, INSET, MARGIN, NAME_PX, RADIUS, RING, SMALL_PX, STRIP_H, STROKE};
use super::view::{paint_head, size};
use super::waiting::{Group, Line, Pane};
use super::waiting_tab::{Ask, Shown, View};
use rusty_term::gui::{
    Chrome, ExternalTab, Pixmap, Poster, Rect, TabConfirm, TabKey, UiText, Weight, icons,
};

/// Height of a row: its title, then the step under it.
const ROW_H: f32 = 44.0;
/// Height of an empty group's note.
const NOTE_H: f32 = 28.0;

/// What a painting was made for: colours, DPI scale and window size.
type Look = (Chrome, f32, usize, usize);

/// One line of the list, top to bottom.
enum Entry<'a> {
    Head(Group, usize),
    Row(&'a Line),
    Note(&'static str),
}

impl Entry<'_> {
    fn height(&self, s: f32) -> f32 {
        s * match self {
            Self::Head(..) => HEAD_H,
            Self::Row(_) => ROW_H + 6.0,
            Self::Note(_) => NOTE_H,
        }
    }
}

/// The pane as entries: each group's heading, then its rows or its note.
fn entries(pane: &Pane) -> Vec<Entry<'_>> {
    let mut out = Vec::new();
    for g in Group::ALL {
        let rows: Vec<&Line> = pane.group(g).collect();
        out.push(Entry::Head(g, rows.len()));
        match pane.empty_note(g) {
            Some(note) => out.push(Entry::Note(note)),
            None => out.extend(rows.into_iter().map(Entry::Row)),
        }
    }
    out
}

/// Paints `shown` for `c` at scale `s` in a window `view` px wide and high.
fn paint(
    shown: &Shown,
    note: Option<&str>,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
    view: (f32, f32),
) -> Pixmap {
    let (w, h) = size(view, s);
    let mut out = Pixmap::clear(w as usize, h as usize);
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    };
    out.fill(whole, RADIUS * s, c.frame);
    let panel = whole.inset(MARGIN * s);
    out.fill(panel, RADIUS * s, c.base);
    out.border(panel, RADIUS * s, s, c.line);
    let (chip, last) = match shown {
        Shown::Loading => ("reading".to_owned(), None),
        Shown::Failed { last, .. } => (last.map_or(String::new(), |p| p.chip()), *last),
        Shown::Ready(p) => (p.chip(), Some(*p)),
    };
    let mut y = paint_head(&mut out, panel, ("Waiting on you", &chip), (c, s), font);
    let x = panel.x + MARGIN * s * 0.75;
    let room = panel.w - 1.5 * MARGIN * s;
    let (px, spx) = (NAME_PX * s, SMALL_PX * s);
    match shown {
        Shown::Loading => {
            out.text(
                font,
                "Reading the board…",
                Weight::Regular,
                px,
                x,
                y + font.centre_drop(px) + 12.0 * s,
                c.muted,
            );
        }
        Shown::Failed { why, .. } => {
            // A word and a mark, never colour alone; `failure` only on the icon.
            out.icon(
                icons::ALERT,
                x,
                y + 6.0 * s,
                ICON * s,
                STROKE * s,
                c.failure,
            );
            let line = format!("Could not read: {why}");
            let line = font.fit(&line, Weight::Regular, px, room - (ICON + 6.0) * s);
            let tx = x + (ICON + 6.0) * s;
            out.text(
                font,
                &line,
                Weight::Regular,
                px,
                tx,
                y + 14.0 * s + font.centre_drop(px),
                c.text,
            );
            y += 30.0 * s;
        }
        Shown::Ready(_) => {}
    }
    if let Some(note) = note {
        let note = font.fit(note, Weight::Regular, spx, room);
        let at = panel.y + panel.h - 34.0 * s;
        out.text(font, &note, Weight::Regular, spx, x, at, c.text);
    }
    let Some(pane) = last else {
        return out;
    };
    let list = entries(pane);
    // The pane cannot see past its credential's reach, so it says so.
    let scope = "Shows what this board credential may read.";
    let scope = font.fit(scope, Weight::Regular, spx, room);
    out.text(
        font,
        &scope,
        Weight::Regular,
        spx,
        x,
        panel.y + panel.h - 14.0 * s,
        c.muted,
    );
    let bottom = panel.y + panel.h - 46.0 * s;
    let at = pane.selected().and_then(|sel| {
        list.iter()
            .position(|e| matches!(e, Entry::Row(l) if (l.group, &l.id) == (sel.group, &sel.id)))
    });
    // Scroll by whole entries until the selected row fits.
    let mut first = 0;
    while let Some(at) = at {
        let used: f32 = list[first..=at].iter().map(|e| e.height(s)).sum();
        if first >= at || y + used <= bottom {
            break;
        }
        first += 1;
    }
    for e in &list[first..] {
        if y + e.height(s) > bottom {
            break;
        }
        match e {
            Entry::Head(g, n) => {
                let head = Rect {
                    x: panel.x,
                    y,
                    w: panel.w,
                    h: HEAD_H * s,
                };
                paint_head(&mut out, head, (g.title(), &n.to_string()), (c, s), font);
            }
            Entry::Note(note) => {
                out.text(
                    font,
                    note,
                    Weight::Regular,
                    spx,
                    x,
                    y + font.centre_drop(spx) + 10.0 * s,
                    c.muted,
                );
            }
            Entry::Row(l) => {
                let r = Rect {
                    x,
                    y,
                    w: room,
                    h: ROW_H * s,
                };
                let picked = pane
                    .selected()
                    .is_some_and(|sel| (sel.group, &sel.id) == (l.group, &l.id));
                out.fill(r, RADIUS * s, c.raised);
                out.border(r, RADIUS * s, s, c.line);
                let pad = 12.0 * s;
                let head = format!("{}  {}", l.id, l.title);
                let head = font.fit(&head, Weight::Medium, px, r.w - 2.0 * pad);
                out.text(
                    font,
                    &head,
                    Weight::Medium,
                    px,
                    r.x + pad,
                    r.y + 15.0 * s + font.centre_drop(px),
                    c.text,
                );
                let step = font.fit(&l.step, Weight::Regular, spx, r.w - 2.0 * pad);
                out.text(
                    font,
                    &step,
                    Weight::Regular,
                    spx,
                    r.x + pad,
                    r.y + 33.0 * s + font.centre_drop(spx),
                    c.muted,
                );
                if picked {
                    out.border(r.inset(s), RADIUS * s, RING * s, c.accent);
                }
            }
        }
        y += e.height(s);
    }
    out
}

/// The tab: the controller, the board it reads through and its last painting.
pub struct WaitingHost {
    view: View,
    dismiss: Dismiss,
    board: Option<Board>,
    open: bool,
    text: UiText,
    painted: Option<(Look, Pixmap)>,
    /// The scale of the last painting, for its place.
    scale: f32,
}

impl WaitingHost {
    /// A closed tab reading through `board` (`None`: a read fails with
    /// [`NO_BOARD`]); `None` if the interface font is broken.
    pub fn new(board: Option<Board>) -> Option<Self> {
        Some(Self {
            view: View::default(),
            dismiss: Dismiss::default(),
            board,
            open: false,
            text: UiText::embedded()?,
            painted: None,
            scale: 1.0,
        })
    }

    /// Runs `ask` on a worker thread. With no board set the reply is that, at
    /// once, and whatever it asks next runs the same way.
    fn send(&mut self, mut ask: Option<Ask>, poster: &Poster) {
        while let Some(a) = ask {
            let Some(board) = self.board.clone() else {
                ask = self.view.reply(a, Err(NO_BOARD));
                continue;
            };
            let poster = poster.clone();
            std::thread::spawn(move || poster.post(Box::new((a, board.run_waiting(a.read)))));
            return;
        }
        self.painted = None;
    }
}

impl WaitingHost {
    /// The row the selection is on, in whatever pane is shown.
    fn selected(&self) -> Option<Line> {
        match self.view.shown() {
            Shown::Ready(p) => p.selected().cloned(),
            Shown::Failed { last, .. } => last.and_then(Pane::selected).cloned(),
            Shown::Loading => None,
        }
    }

    /// The read after a card was moved to Done: only while the tab is open. A
    /// move that lands after a close still reports, but starts no read, so
    /// reopening issues its own fresh one.
    fn refresh_after_move(&mut self, moved: bool) -> Option<Ask> {
        if moved && self.open {
            self.view.refresh()
        } else {
            None
        }
    }

    /// Runs one step of the dismiss flow on a worker thread; with no board
    /// the reply is that, at once.
    fn send_dismiss(&mut self, mut step: Option<Step>, poster: &Poster) {
        while let Some(st) = step {
            let Some(board) = self.board.clone() else {
                step = self.dismiss.reply(st.token, &Reply::failed(NO_BOARD));
                continue;
            };
            let poster = poster.clone();
            std::thread::spawn(move || {
                let reply = match &st.call {
                    DismissCall::Read(r) => board.run_read(r),
                    DismissCall::Write(w) => board.run_write(w),
                };
                poster.post(Box::new((st, reply)));
            });
            return;
        }
        self.painted = None;
    }
}

impl ExternalTab for WaitingHost {
    fn title(&self) -> &'static str {
        "waiting on you"
    }

    fn is_open(&self) -> bool {
        self.open
    }

    /// Show the tab and read; opening while a read is out asks nothing.
    fn open(&mut self, poster: &Poster) {
        self.open = true;
        self.painted = None;
        let ask = self.view.refresh();
        self.send(ask, poster);
    }

    fn close(&mut self) {
        self.open = false;
        self.painted = None;
        self.dismiss.abandon();
        self.view.abandon();
    }

    fn confirm(&self) -> Option<TabConfirm> {
        self.dismiss.panel()
    }

    fn key(&mut self, key: TabKey, poster: &Poster) {
        match key {
            TabKey::Escape | TabKey::Pick(0) => self.dismiss.cancel(),
            TabKey::Pick(_) => {
                let step = self.dismiss.confirm();
                self.send_dismiss(step, poster);
            }
            // A, never Enter: the confirm shows what it will send.
            TabKey::Approve => {
                let step = self.dismiss.start(self.selected().as_ref());
                self.send_dismiss(step, poster);
            }
            _ if self.dismiss.busy() => return,
            TabKey::Up => self.view.step(-1),
            TabKey::Down => self.view.step(1),
            TabKey::Refresh => {
                let ask = self.view.refresh();
                self.send(ask, poster);
            }
            _ => return,
        }
        self.painted = None;
    }

    fn event(&mut self, payload: Box<dyn Any + Send>, poster: &Poster) {
        let payload = match payload.downcast::<(Step, Reply)>() {
            Ok(done) => {
                let (step, reply) = *done;
                let next = self.dismiss.reply(step.token, &reply);
                self.painted = None;
                self.send_dismiss(next, poster);
                let moved = self.dismiss.take_moved();
                let ask = self.refresh_after_move(moved);
                self.send(ask, poster);
                return;
            }
            Err(other) => other,
        };
        let Ok(reply) = payload.downcast::<(Ask, Reply)>() else {
            return;
        };
        let (ask, reply) = *reply;
        let body = reply.body.as_str();
        let next = self
            .view
            .reply(ask, if reply.ok { Ok(body) } else { Err(body) });
        self.painted = None;
        self.send(next, poster);
    }

    fn repaint(&mut self, chrome: Chrome, scale: f32, view: (f32, f32)) {
        if !self.open {
            return;
        }
        let look = (chrome, scale, view.0 as usize, view.1 as usize);
        if matches!(&self.painted, Some((l, _)) if *l == look) {
            return;
        }
        self.scale = scale;
        let note = self.dismiss.note();
        let pixmap = paint(
            &self.view.shown(),
            note,
            (&chrome, scale),
            &mut self.text,
            view,
        );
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
    use crate::lel::parse;
    use rusty_term::core::Theme;

    const INBOX: &str = include_str!("testdata/lel_inbox.json");

    fn chrome() -> Chrome {
        Chrome::from_theme(&Theme::default())
    }

    fn font() -> UiText {
        UiText::embedded().expect("font")
    }

    fn pane() -> Pane {
        let rows = parse(INBOX).expect("inbox");
        Pane::new(&rows, &[], &[], None)
    }

    fn pixels(shown: &Shown, view: (f32, f32)) -> Pixmap {
        paint(shown, None, (&chrome(), 1.0), &mut font(), view)
    }

    #[test]
    fn closed_paints_nothing_and_open_sits_under_the_strip() {
        let mut host = WaitingHost::new(None).expect("font");
        host.repaint(chrome(), 2.0, (1400.0, 900.0));
        assert!(!host.is_open() && host.painted().is_none());
        host.open = true;
        host.repaint(chrome(), 2.0, (1400.0, 900.0));
        let (_, at) = host.painted().expect("painted");
        assert_eq!(at, (16, 120));
        host.close();
        assert!(host.painted().is_none());
    }

    #[test]
    fn loading_failed_and_ready_look_different() {
        let p = pane();
        let view = (900.0, 700.0);
        let loading = pixels(&Shown::Loading, view);
        let failed = pixels(
            &Shown::Failed {
                why: "exit 1",
                last: None,
            },
            view,
        );
        let ready = pixels(&Shown::Ready(&p), view);
        assert_ne!(loading, failed);
        assert_ne!(loading, ready);
        assert_ne!(failed, ready);
    }

    #[test]
    fn a_failure_keeps_the_last_pane_under_its_reason() {
        let p = pane();
        let view = (900.0, 700.0);
        let alone = pixels(
            &Shown::Failed {
                why: "exit 1",
                last: None,
            },
            view,
        );
        let kept = pixels(
            &Shown::Failed {
                why: "exit 1",
                last: Some(&p),
            },
            view,
        );
        assert_ne!(alone, kept);
    }

    #[test]
    fn a_confirmed_empty_pane_says_so_in_words_for_each_group() {
        let none = Pane::new(&[], &[], &[], None);
        let list = entries(&none);
        let notes: Vec<_> = list
            .iter()
            .filter_map(|e| match e {
                Entry::Note(n) => Some(*n),
                _ => None,
            })
            .collect();
        assert_eq!(notes, Group::ALL.map(Group::empty));
    }

    #[test]
    fn a_note_is_painted_with_or_without_a_pane() {
        let p = pane();
        let view = (900.0, 700.0);
        let note = Some("Moved #7 to Done");
        let shown = |s: &Shown, n| paint(s, n, (&chrome(), 1.0), &mut font(), view);
        assert_ne!(
            shown(&Shown::Ready(&p), None),
            shown(&Shown::Ready(&p), note)
        );
        assert_ne!(shown(&Shown::Loading, None), shown(&Shown::Loading, note));
    }

    #[test]
    fn the_host_has_no_confirm_until_a_dismiss_asks() {
        let host = WaitingHost::new(None).expect("font");
        assert!(host.confirm().is_none());
    }

    #[test]
    fn a_small_window_paints_without_panicking_at_any_selection() {
        let mut p = pane();
        for _ in 0..p.len() {
            p.step(1);
            let _ = pixels(&Shown::Ready(&p), (300.0, 220.0));
        }
    }

    #[test]
    fn only_up_down_and_refresh_do_anything_here() {
        let src = include_str!("waiting_ui.rs");
        let code = src.split("#[cfg(test)]").next().unwrap_or(src);
        assert!(!code.contains("Write::Approve") && !code.contains("inbox_act"));
    }

    #[test]
    fn a_move_landing_after_close_starts_no_read_and_reopening_reads_fresh() {
        let mut host = WaitingHost::new(None).expect("font");
        host.open = true;
        host.close();
        assert_eq!(host.refresh_after_move(true), None);
        assert!(!host.view.busy(), "no read started behind a closed tab");
        // Reopening asks for its own read with a new token.
        let fresh = host.view.refresh();
        assert!(fresh.is_some());
    }

    #[test]
    fn a_move_landing_while_open_refreshes_and_no_move_asks_nothing() {
        let mut host = WaitingHost::new(None).expect("font");
        host.open = true;
        assert_eq!(host.refresh_after_move(false), None);
        assert!(host.refresh_after_move(true).is_some());
    }
}
