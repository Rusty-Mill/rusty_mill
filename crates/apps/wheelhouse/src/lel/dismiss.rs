//! Dismiss on a Choose row of the "waiting on you" tab (card #1871, slice 3).
//!
//! Pure like [`super::waiting_tab`]: no pixels, no I/O. A key returns the
//! [`Step`] the host must run through the board client and the host feeds the
//! reply back. At most one step is in flight, and a reply whose token is not
//! its own is dropped. Design: `docs/projects/let-em-loose/1871-waiting-on-you-pane-design.md`
//! (D1229) and D1261 for the write flow.
//!
//! The flow is: `board_whoami` (once) must show a credential that may move
//! and comment; `card_get` re-reads the card, which must be open and must not
//! carry `needs-hands-on` (Done would strip both wait tags and hide the
//! step); a confirm shows exactly what will be sent and sends nothing until
//! Confirm; then `card_move` to Done fenced on the `rev` shown, and only when
//! the board accepted it, one `card_comment`. The two writes are separate ops,
//! never composed and never retried. The board stays the judge of every one.

use rusty_board_ui::view::detail;
use rusty_board_ui::write::{Access, CommentKind, Kind, Settled};
use rusty_board_ui::{Read, Reply, Write};
use rusty_term::gui::TabConfirm;

use super::waiting::Line;

/// The `card_move` state line of a dismissed card.
const STATE: &str = "dismissed by Nano";
/// The `card_comment` text of a dismissed card.
const COMMENT: &str = "dismissed";
/// The tag that puts a card on the Choose list; without it nothing is left
/// to dismiss.
const NANO: &str = "needs-nano";
/// The tag that keeps a card from being dismissed: a step is still Nano's.
const HANDS_ON: &str = "needs-hands-on";

/// What the host must ask the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Call {
    Read(Read),
    Write(Write),
}

/// One call with the token its reply must carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    pub token: u64,
    pub call: Call,
}

/// The card the confirm is about, as `card_get` just showed it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    id: String,
    title: String,
    rev: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Idle,
    /// `board_whoami` is out for this card.
    Access { id: String },
    /// `card_get` is out.
    Card { id: String },
    /// The confirm is up; nothing has been sent.
    Confirm(Target),
    /// The move is out.
    Moving(Target),
    /// The move was accepted; the comment is out.
    Commenting(Target),
}

/// The controller.
#[derive(Debug, Default)]
pub(crate) struct Dismiss {
    phase: Phase,
    access: Option<Access>,
    /// The token of the call in flight.
    out: Option<u64>,
    seq: u64,
    note: Option<String>,
    /// A card was moved to Done since the last [`Dismiss::take_moved`].
    moved: bool,
}

impl Dismiss {
    /// What happened last, in words: a refusal or the result.
    pub(crate) fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// Whether a call is out or the confirm is up: other keys wait.
    pub(crate) fn busy(&self) -> bool {
        self.phase != Phase::Idle
    }

    /// Whether a card was moved to Done since the last call: the host reads
    /// the pane again.
    pub(crate) fn take_moved(&mut self) -> bool {
        std::mem::take(&mut self.moved)
    }

    /// The Dismiss key on `line`. Only a Choose row can be dismissed.
    pub(crate) fn start(&mut self, line: Option<&Line>) -> Option<Step> {
        if self.busy() {
            return None;
        }
        self.note = None;
        let line = line?;
        if !line.group.can_dismiss() {
            self.note = Some("Only a Choose card can be dismissed".to_owned());
            return None;
        }
        let id = line.id.clone();
        match &self.access {
            Some(a) => self.after_access(a.clone(), id),
            None => {
                self.phase = Phase::Access { id };
                Some(self.step(Call::Read(Read::Whoami)))
            }
        }
    }

    /// The confirm's popover, while it is up.
    pub(crate) fn panel(&self) -> Option<TabConfirm> {
        let Phase::Confirm(t) = &self.phase else {
            return None;
        };
        Some(TabConfirm {
            title: format!("Dismiss {}?", t.id),
            body: format!(
                "{}\n\nThis moves the card to Done and adds the note \"{COMMENT}\". It is sent as two board calls, fenced on revision {}. Nothing is sent until you press Dismiss.",
                t.title, t.rev
            ),
            buttons: vec!["Cancel".to_owned(), "Dismiss".to_owned()],
            lead: 1,
        })
    }

    /// Leaves the confirm without sending anything.
    pub(crate) fn cancel(&mut self) {
        if matches!(self.phase, Phase::Confirm(_)) {
            self.phase = Phase::Idle;
        }
    }

    /// The confirm's Dismiss button: the move, fenced on the revision shown.
    pub(crate) fn confirm(&mut self) -> Option<Step> {
        let Phase::Confirm(t) = std::mem::take(&mut self.phase) else {
            return None;
        };
        let write = Write::Move {
            id: t.id.clone(),
            to: "done".to_owned(),
            state: Some(STATE.to_owned()),
            if_rev: t.rev,
        };
        self.phase = Phase::Moving(t);
        Some(self.step(Call::Write(write)))
    }

    /// Takes the reply to the call in flight; a reply that is not for it is
    /// dropped. Returns the next call, if the flow goes on.
    pub(crate) fn reply(&mut self, token: u64, reply: &Reply) -> Option<Step> {
        if self.out != Some(token) {
            return None;
        }
        self.out = None;
        match std::mem::take(&mut self.phase) {
            Phase::Access { id } => self.accessed(id, reply),
            Phase::Card { id } => self.carded(&id, reply),
            Phase::Moving(t) => self.moved_to_done(t, reply),
            Phase::Commenting(t) => {
                self.note = Some(match comment(&t).settle(reply) {
                    Settled::Done => format!("Dismissed {}", t.id),
                    other => format!(
                        "Moved {} to Done, but the note was not added: {}",
                        t.id,
                        why(&other)
                    ),
                });
                None
            }
            idle @ (Phase::Idle | Phase::Confirm(_)) => {
                self.phase = idle;
                None
            }
        }
    }

    fn step(&mut self, call: Call) -> Step {
        self.seq += 1;
        self.out = Some(self.seq);
        Step {
            token: self.seq,
            call,
        }
    }

    fn accessed(&mut self, id: String, reply: &Reply) -> Option<Step> {
        if !reply.ok {
            self.note = Some(format!("Could not check the credential: {}", reply.body));
            return None;
        }
        match Access::parse(&reply.body) {
            Ok(a) => {
                self.access = Some(a.clone());
                self.after_access(a, id)
            }
            Err(e) => {
                self.note = Some(format!("Could not check the credential: {e}"));
                None
            }
        }
    }

    fn after_access(&mut self, a: Access, id: String) -> Option<Step> {
        if !(a.allows(Kind::Move) && a.allows(Kind::Comment)) {
            self.note = Some("This credential cannot move or comment on cards".to_owned());
            return None;
        }
        self.phase = Phase::Card { id: id.clone() };
        Some(self.step(Call::Read(Read::Card { id })))
    }

    fn carded(&mut self, id: &str, reply: &Reply) -> Option<Step> {
        if !reply.ok {
            self.note = Some(format!("Could not read {id}: {}", reply.body));
            return None;
        }
        let d = match detail(&reply.body) {
            Ok(d) => d,
            Err(e) => {
                self.note = Some(format!("Could not read {id}: {e}"));
                return None;
            }
        };
        let refusal = if d.column == "done" {
            Some(format!("{id} is already Done"))
        } else if d.tags.iter().any(|t| t == HANDS_ON) {
            Some(format!(
                "{id} still needs hands-on work, so it is not dismissed"
            ))
        } else if !d.tags.iter().any(|t| t == NANO) {
            Some(format!("{id} is no longer waiting on a choice"))
        } else if d.rev.is_none() {
            Some(format!("{id} has no revision to fence on"))
        } else {
            None
        };
        if let Some(why) = refusal {
            self.note = Some(why);
            return None;
        }
        self.phase = Phase::Confirm(Target {
            id: id.to_owned(),
            title: d.title,
            rev: d.rev.unwrap_or_default(),
        });
        None
    }

    fn moved_to_done(&mut self, t: Target, reply: &Reply) -> Option<Step> {
        let write = Write::Move {
            id: t.id.clone(),
            to: "done".to_owned(),
            state: Some(STATE.to_owned()),
            if_rev: t.rev,
        };
        match write.settle(reply) {
            Settled::Done => {
                self.moved = true;
                let c = comment(&t);
                self.phase = Phase::Commenting(t);
                Some(self.step(Call::Write(c)))
            }
            other => {
                self.note = Some(format!("{} not dismissed: {}", t.id, why(&other)));
                None
            }
        }
    }
}

fn comment(t: &Target) -> Write {
    Write::Comment {
        id: t.id.clone(),
        text: COMMENT.to_owned(),
        kind: CommentKind::Note,
        resolves: None,
    }
}

/// What a write that did not finish says, in words, the board's own text kept.
fn why(settled: &Settled) -> String {
    match settled {
        Settled::Refused(w) => w.clone(),
        Settled::Unknown(w) => format!("the outcome is unknown ({w}); read the card again"),
        Settled::Stale => "the card changed since it was read; read it again".to_owned(),
        Settled::Done | Settled::Approved { .. } => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lel::waiting::{CardRow, Group, Pane, parse_cards};

    fn ok(body: &str) -> Reply {
        Reply {
            ok: true,
            body: body.to_owned(),
        }
    }

    const ADMIN: &str = r#"{"authenticated":true,"capabilities":["admin"]}"#;

    fn card(tags: &str, column: &str, rev: u64) -> String {
        format!(
            r#"{{"card":{{"number":7,"rev":{rev},"title":"Pick the colour","project":"p","column":"{column}","tags":[{tags}]}}}}"#
        )
    }

    fn rows(n: u64, tag: &str) -> Vec<CardRow> {
        let json = format!(
            r#"[{{"id":"00000000-0000-4000-8000-0000000000{n:02}","number":{n},"title":"c{n}","rev":1,"created_ms":{n},"column":"ready","tags":["{tag}"]}}]"#
        );
        parse_cards(&json, tag).expect("cards")
    }

    fn choose_line() -> Line {
        let pane = Pane::new(
            &[],
            &rows(7, "needs-nano"),
            &rows(8, "needs-hands-on"),
            None,
        );
        pane.group(Group::Choose).next().expect("choose").clone()
    }

    fn do_line() -> Line {
        let pane = Pane::new(&[], &[], &rows(8, "needs-hands-on"), None);
        pane.group(Group::Do).next().expect("do").clone()
    }

    /// Runs the flow up to the confirm.
    fn to_confirm(d: &mut Dismiss) {
        let whoami = d.start(Some(&choose_line())).expect("whoami");
        assert_eq!(whoami.call, Call::Read(Read::Whoami));
        let get = d.reply(whoami.token, &ok(ADMIN)).expect("card_get");
        assert_eq!(get.call, Call::Read(Read::Card { id: "#7".into() }));
        assert_eq!(
            d.reply(get.token, &ok(&card(r#""needs-nano""#, "ready", 5))),
            None
        );
        assert!(d.panel().is_some());
    }

    #[test]
    fn the_happy_path_asks_then_moves_fenced_then_comments() {
        let mut d = Dismiss::default();
        to_confirm(&mut d);
        let panel = d.panel().unwrap();
        assert_eq!(panel.title, "Dismiss #7?");
        assert!(panel.body.contains("Pick the colour") && panel.body.contains("revision 5"));
        let mv = d.confirm().expect("move");
        let Call::Write(Write::Move { id, to, if_rev, .. }) = &mv.call else {
            panic!("{:?}", mv.call)
        };
        assert_eq!((id.as_str(), to.as_str(), *if_rev), ("#7", "done", 5));
        let note = d.reply(mv.token, &ok("{}")).expect("comment");
        assert!(matches!(note.call, Call::Write(Write::Comment { .. })));
        assert!(d.take_moved() && !d.take_moved());
        assert_eq!(d.reply(note.token, &ok("{}")), None);
        assert_eq!(d.note(), Some("Dismissed #7"));
        assert!(!d.busy());
    }

    #[test]
    fn nothing_is_sent_before_confirm_and_cancel_sends_nothing() {
        let mut d = Dismiss::default();
        to_confirm(&mut d);
        assert!(d.busy());
        d.cancel();
        assert!(!d.busy() && d.panel().is_none());
        assert_eq!(d.confirm(), None, "no confirm without a panel");
    }

    #[test]
    fn only_a_choose_row_can_be_dismissed() {
        let mut d = Dismiss::default();
        assert_eq!(d.start(Some(&do_line())), None);
        assert!(d.note().is_some_and(|n| n.contains("Choose")));
        assert_eq!(d.start(None), None);
    }

    #[test]
    fn a_credential_that_cannot_move_or_comment_is_refused_and_remembered() {
        let mut d = Dismiss::default();
        let whoami = d.start(Some(&choose_line())).unwrap();
        let none = r#"{"authenticated":true,"capabilities":[]}"#;
        assert_eq!(d.reply(whoami.token, &ok(none)), None);
        assert!(d.note().is_some_and(|n| n.contains("cannot move")));
        assert_eq!(d.start(Some(&choose_line())), None, "no second whoami");
    }

    #[test]
    fn a_card_no_longer_tagged_for_nano_is_not_dismissed() {
        let mut d = Dismiss::default();
        let whoami = d.start(Some(&choose_line())).unwrap();
        let get = d.reply(whoami.token, &ok(ADMIN)).unwrap();
        let taken = card("", "building", 5);
        assert_eq!(d.reply(get.token, &ok(&taken)), None);
        assert!(d.note().is_some_and(|n| n.contains("no longer waiting")));
        assert!(d.panel().is_none() && !d.busy());
    }

    #[test]
    fn a_card_still_needing_hands_on_work_is_not_dismissed() {
        let mut d = Dismiss::default();
        let whoami = d.start(Some(&choose_line())).unwrap();
        let get = d.reply(whoami.token, &ok(ADMIN)).unwrap();
        let both = card(r#""needs-nano","needs-hands-on""#, "ready", 5);
        assert_eq!(d.reply(get.token, &ok(&both)), None);
        assert!(d.note().is_some_and(|n| n.contains("hands-on")));
        assert!(d.panel().is_none() && !d.busy());
    }

    #[test]
    fn a_done_card_and_an_unreadable_card_are_not_dismissed() {
        for body in [card(r#""needs-nano""#, "done", 5), "nope".to_owned()] {
            let mut d = Dismiss::default();
            let whoami = d.start(Some(&choose_line())).unwrap();
            let get = d.reply(whoami.token, &ok(ADMIN)).unwrap();
            assert_eq!(d.reply(get.token, &ok(&body)), None);
            assert!(d.note().is_some() && d.panel().is_none(), "{body}");
        }
    }

    #[test]
    fn a_stray_reply_is_dropped() {
        let mut d = Dismiss::default();
        let whoami = d.start(Some(&choose_line())).unwrap();
        assert_eq!(d.reply(whoami.token + 9, &ok(ADMIN)), None);
        assert!(d.busy(), "the call is still out");
        assert!(d.reply(whoami.token, &ok(ADMIN)).is_some());
    }

    #[test]
    fn a_refused_move_sends_no_comment_and_says_why() {
        let mut d = Dismiss::default();
        to_confirm(&mut d);
        let mv = d.confirm().unwrap();
        let refused = Reply {
            ok: false,
            body: "card_move: HTTP 409: card changed (if_rev)".to_owned(),
        };
        assert_eq!(d.reply(mv.token, &refused), None);
        assert!(
            d.note()
                .is_some_and(|n| n.contains("not dismissed") && n.contains("if_rev"))
        );
        assert!(!d.take_moved() && !d.busy());
    }

    #[test]
    fn an_unknown_move_outcome_says_so_and_sends_no_comment() {
        let mut d = Dismiss::default();
        to_confirm(&mut d);
        let mv = d.confirm().unwrap();
        let lost = Reply::failed("The board did not answer in time");
        assert_eq!(d.reply(mv.token, &lost), None);
        assert!(d.note().is_some_and(|n| n.contains("unknown")));
        assert!(!d.take_moved());
    }

    #[test]
    fn a_failed_comment_after_the_move_is_said_and_not_retried() {
        let mut d = Dismiss::default();
        to_confirm(&mut d);
        let mv = d.confirm().unwrap();
        let note = d.reply(mv.token, &ok("{}")).unwrap();
        let refused = Reply {
            ok: false,
            body: "card_comment: HTTP 403: no".to_owned(),
        };
        assert_eq!(d.reply(note.token, &refused), None);
        assert!(
            d.note()
                .is_some_and(|n| n.contains("Moved #7 to Done, but the note"))
        );
        assert!(d.take_moved(), "the card is Done: the pane reads again");
    }

    #[test]
    fn only_the_two_dismiss_writes_are_ever_named() {
        let src = include_str!("dismiss.rs");
        let code = src.split("#[cfg(test)]").next().unwrap_or(src);
        for other in ["Write::Approve", "Write::InboxAct", "card_close"] {
            assert!(!code.contains(other), "{other}");
        }
    }
}
