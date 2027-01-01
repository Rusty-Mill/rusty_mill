#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the controller lands first; the window hosts it next (card #1871)"
    )
)]
//! "Waiting on you" controller (card #1871, slice 2a): three board reads,
//! one at a time, into one [`Pane`].
//!
//! Pure like [`super::tab`]: no pixels, no I/O. [`View::refresh`] returns the
//! [`Read`] the shell must make (through `rusty_mill_board --call`, never a
//! token in the GUI); [`View::reply`] takes its answer and returns the next.
//! At most one read is in flight, and a reply that is not for it is dropped.
//! Read-only: nothing here writes to the board.
//!
//! Only a refresh whose three reads all came back whole can show the pane,
//! so "Nothing waiting on you" never stands for not loaded, failed or partial
//! (design: "Empty is confirmed, not assumed"). A refresh that fails keeps the
//! last good pane on screen beside the reason.

use super::waiting::{CardRow, Group, Pane, parse_cards};
use super::{Row, parse};

/// A read the shell must make; its reply goes to [`View::reply`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Read {
    /// `inbox_list`.
    Inbox,
    /// `board_list` of the cards tagged for this group (Choose or Do).
    Cards(Group),
}

impl Read {
    /// The card tag the read asks for, or `None` for the inbox.
    pub(crate) fn tag(self) -> Option<&'static str> {
        match self {
            Self::Inbox => None,
            Self::Cards(Group::Choose) => Some("needs-nano"),
            Self::Cards(_) => Some("needs-hands-on"),
        }
    }
}

/// A read the shell must make, with the token its reply must carry. The
/// token is new for every read, so a late reply from an earlier refresh can
/// never answer a later one that asks for the same [`Read`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ask {
    pub token: u64,
    pub read: Read,
}

/// The reads of one refresh, in order.
const ORDER: [Read; 3] = [
    Read::Inbox,
    Read::Cards(Group::Choose),
    Read::Cards(Group::Do),
];

/// What the view can honestly say now.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Shown<'a> {
    /// Nothing has been read yet, or the first read is out.
    Loading,
    /// The last refresh failed; `last` is the previous good pane, if any.
    Failed {
        why: &'a str,
        last: Option<&'a Pane>,
    },
    /// Every read of the last refresh came back whole.
    Ready(&'a Pane),
}

#[derive(Debug, Default)]
struct Got {
    decisions: Vec<Row>,
    choose: Vec<CardRow>,
}

/// The controller.
#[derive(Debug, Default)]
pub(crate) struct View {
    pane: Option<Pane>,
    failed: Option<String>,
    /// The read in flight and what the earlier ones returned.
    out: Option<(usize, Got, u64)>,
    /// The last token handed out.
    seq: u64,
}

impl View {
    /// What to show now.
    pub(crate) fn shown(&self) -> Shown<'_> {
        match (&self.failed, &self.pane) {
            (Some(why), last) => Shown::Failed {
                why,
                last: last.as_ref(),
            },
            (None, Some(p)) => Shown::Ready(p),
            (None, None) => Shown::Loading,
        }
    }

    /// Whether a read is out.
    pub(crate) fn busy(&self) -> bool {
        self.out.is_some()
    }

    /// The tab closed: forget a read in flight, so a late reply is dropped
    /// and reopening reads again instead of waiting on a reply that no
    /// longer matters.
    pub(crate) fn abandon(&mut self) {
        self.out = None;
    }

    /// Starts a refresh. `None` while one is already running.
    pub(crate) fn refresh(&mut self) -> Option<Ask> {
        if self.out.is_some() {
            return None;
        }
        Some(self.ask(0, Got::default()))
    }

    fn ask(&mut self, i: usize, got: Got) -> Ask {
        self.seq += 1;
        self.out = Some((i, got, self.seq));
        Ask {
            token: self.seq,
            read: ORDER[i],
        }
    }

    /// Moves the selection, when there is a pane to move in.
    pub(crate) fn step(&mut self, delta: isize) {
        if let Some(p) = &mut self.pane {
            p.step(delta);
        }
    }

    /// Takes the reply to `ask`. Returns the next read, if the refresh
    /// goes on. A reply whose token is not the read in flight's is dropped.
    pub(crate) fn reply(&mut self, ask: Ask, reply: Result<&str, &str>) -> Option<Ask> {
        let read = ask.read;
        let (i, mut got, token) = self.out.take()?;
        if token != ask.token {
            self.out = Some((i, got, token));
            return None;
        }
        match self.take(read, reply, &mut got) {
            Err(why) => {
                self.failed = Some(format!("{}: {why}", describe(read)));
                None
            }
            Ok(Some(todo)) => self.finish(got, &todo),
            Ok(None) => Some(self.ask(i + 1, got)),
        }
    }

    /// Files one reply in `got`; the cards of the last read come back as `Some`.
    fn take(
        &self,
        read: Read,
        reply: Result<&str, &str>,
        got: &mut Got,
    ) -> Result<Option<Vec<CardRow>>, String> {
        let text = reply.map_err(str::to_owned)?;
        match read {
            Read::Inbox => got.decisions = parse(text).map_err(|e| e.to_string())?,
            Read::Cards(Group::Choose) => {
                got.choose = cards(read, text)?;
            }
            Read::Cards(_) => return cards(read, text).map(Some),
        }
        Ok(None)
    }

    /// All three reads are in: refuse a card read at two revisions, else show.
    fn finish(&mut self, got: Got, todo: &[CardRow]) -> Option<Ask> {
        let split = got
            .choose
            .iter()
            .find(|c| todo.iter().any(|t| t.number == c.number && t.rev != c.rev));
        if let Some(c) = split {
            self.failed = Some(format!(
                "card #{} changed between the reads; refresh again",
                c.number
            ));
            return None;
        }
        self.pane = Some(Pane::new(
            &got.decisions,
            &got.choose,
            todo,
            self.pane.as_ref(),
        ));
        self.failed = None;
        None
    }
}

fn cards(read: Read, text: &str) -> Result<Vec<CardRow>, String> {
    let tag = read.tag().unwrap_or_default();
    parse_cards(text, tag).map_err(|e| e.to_string())
}

fn describe(read: Read) -> &'static str {
    match read {
        Read::Inbox => "the inbox read failed",
        Read::Cards(Group::Choose) => "the Choose read failed",
        Read::Cards(_) => "the Do read failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INBOX: &str = include_str!("testdata/lel_inbox.json");
    const ID: &str = "00000000-0000-4000-8000-0000000000";

    fn cards(n: u32, rev: u32, tag: &str) -> String {
        format!(
            r#"{{"cards":[{{"id":"{ID}{n:02}","number":{n},"title":"c{n}","rev":{rev},"project":"p","created_ms":{n},"column":"ready","tags":["{tag}"]}}],"next_cursor":null}}"#
        )
    }

    /// The shell answering the read in flight, with its token.
    fn ans(v: &mut View, read: Read, reply: Result<&str, &str>) -> Option<Ask> {
        let token = v.seq;
        v.reply(Ask { token, read }, reply)
    }

    /// Runs a whole refresh with these replies.
    fn run(v: &mut View, inbox: &str, choose: &str, todo: &str) {
        let mut ask = v.refresh();
        for text in [inbox, choose, todo] {
            ask = v.reply(ask.expect("a read is out"), Ok(text));
        }
        assert_eq!(ask, None);
    }

    #[test]
    fn nothing_read_is_loading_never_empty() {
        let mut v = View::default();
        assert_eq!(v.shown(), Shown::Loading);
        assert_eq!(v.refresh().map(|a| a.read), Some(Read::Inbox));
        assert_eq!(v.shown(), Shown::Loading);
    }

    #[test]
    fn three_whole_reads_show_the_pane() {
        let mut v = View::default();
        run(
            &mut v,
            INBOX,
            &cards(1, 1, "needs-nano"),
            &cards(2, 1, "needs-hands-on"),
        );
        let Shown::Ready(p) = v.shown() else {
            panic!("{:?}", v.shown());
        };
        assert_eq!(p.group(Group::Choose).count(), 1);
        assert_eq!(p.group(Group::Do).count(), 1);
        assert!(!v.busy());
    }

    #[test]
    fn a_confirmed_empty_read_is_ready_and_says_so() {
        let mut v = View::default();
        let none = r#"{"cards":[],"next_cursor":null}"#;
        run(&mut v, "[]", none, none);
        let Shown::Ready(p) = v.shown() else {
            panic!("{:?}", v.shown());
        };
        assert_eq!(p.len(), 0);
        assert_eq!(p.empty_note(Group::Do), Some(Group::Do.empty()));
    }

    #[test]
    fn the_selection_moves_only_over_a_shown_pane() {
        let mut v = View::default();
        v.step(1);
        run(
            &mut v,
            INBOX,
            &cards(1, 1, "needs-nano"),
            &cards(2, 1, "needs-hands-on"),
        );
        let Shown::Ready(p) = v.shown() else { panic!() };
        let first = p.selected().map(|l| l.id.clone());
        v.step(1);
        let Shown::Ready(p) = v.shown() else { panic!() };
        assert_ne!(p.selected().map(|l| l.id.clone()), first);
    }

    #[test]
    fn one_read_at_a_time_and_a_stray_reply_is_dropped() {
        let mut v = View::default();
        let first = v.refresh().unwrap();
        assert_eq!(first.read, Read::Inbox);
        assert_eq!(v.refresh(), None, "already reading");
        let stray = Ask {
            token: first.token + 7,
            read: Read::Inbox,
        };
        assert_eq!(v.reply(stray, Ok("[]")), None);
        assert!(v.busy(), "the stray reply left the read in flight");
        let next = v.reply(first, Ok(INBOX)).unwrap();
        assert_eq!(next.read, Read::Cards(Group::Choose));
    }

    #[test]
    fn a_late_reply_of_an_earlier_refresh_cannot_answer_a_later_one() {
        let mut v = View::default();
        let old = v.refresh().unwrap();
        v.reply(old, Err("slow, then failed"));
        let new = v.refresh().unwrap();
        assert_eq!(new.read, old.read, "the same read is pending again");
        assert_ne!(new.token, old.token);
        assert_eq!(
            v.reply(old, Ok("[]")),
            None,
            "the old empty inbox is refused"
        );
        assert!(v.busy());
        assert_eq!(
            v.shown(),
            Shown::Failed {
                why: "the inbox read failed: slow, then failed",
                last: None
            }
        );
    }

    #[test]
    fn a_failed_read_is_not_empty_and_keeps_the_last_pane() {
        let mut v = View::default();
        let (c, d) = (cards(1, 1, "needs-nano"), cards(2, 1, "needs-hands-on"));
        run(&mut v, INBOX, &c, &d);
        let before = v.shown();
        assert!(matches!(before, Shown::Ready(_)));
        v.refresh();
        ans(&mut v, Read::Inbox, Ok(INBOX));
        assert_eq!(ans(&mut v, Read::Cards(Group::Choose), Err("exit 1")), None);
        let Shown::Failed { why, last } = v.shown() else {
            panic!("{:?}", v.shown());
        };
        assert!(
            why.contains("Choose read failed") && why.contains("exit 1"),
            "{why}"
        );
        assert!(last.is_some_and(|p| p.len() > 0));
        assert!(!v.busy(), "a failed refresh can be started again");
        assert!(v.refresh().is_some());
    }

    #[test]
    fn a_failed_first_read_has_no_pane_to_show() {
        let mut v = View::default();
        v.refresh();
        ans(&mut v, Read::Inbox, Err("no board"));
        assert!(matches!(v.shown(), Shown::Failed { last: None, .. }));
    }

    #[test]
    fn a_paged_card_read_fails_the_refresh() {
        let mut v = View::default();
        v.refresh();
        ans(&mut v, Read::Inbox, Ok(INBOX));
        ans(
            &mut v,
            Read::Cards(Group::Choose),
            Ok(r#"{"cards":[],"next_cursor":"x"}"#),
        );
        assert!(matches!(v.shown(), Shown::Failed { .. }));
    }

    #[test]
    fn a_card_read_at_two_revisions_refuses_the_refresh() {
        let mut v = View::default();
        let mut ask = v.refresh();
        let both = |rev, tag: &str| {
            format!(
                r#"{{"cards":[{{"id":"{ID}01","number":1,"title":"c","rev":{rev},"project":"p","created_ms":1,"column":"ready","tags":["needs-nano","needs-hands-on"]}}],"next_cursor":null}}"#
            )
            .replace("needs-nano\",\"needs-hands-on", tag)
        };
        for text in [
            INBOX.to_owned(),
            both(1, "needs-nano"),
            both(2, "needs-hands-on"),
        ] {
            ask = v.reply(ask.unwrap(), Ok(&text));
        }
        let Shown::Failed { why, .. } = v.shown() else {
            panic!("{:?}", v.shown());
        };
        assert!(why.contains("#1 changed"), "{why}");
    }

    #[test]
    fn closing_mid_refresh_drops_the_late_reply_and_reopening_reads_again() {
        let mut v = View::default();
        let first = v.refresh().expect("a read");
        v.abandon();
        assert!(!v.busy());
        assert_eq!(v.reply(first, Ok(INBOX)), None, "a late reply is dropped");
        assert_eq!(v.shown(), Shown::Loading);
        let again = v.refresh().expect("reopening asks again");
        assert_ne!(again.token, first.token);
    }
}
