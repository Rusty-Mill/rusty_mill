//! Dismiss on a Choose row of the "waiting on you" tab (card #1871, slice 3).
//!
//! Pure like [`super::waiting_tab`]: no pixels, no I/O. A key returns the
//! [`Step`] the host must run through the board client and the host feeds the
//! reply back. At most one step is in flight, and a reply whose token is not
//! its own is dropped. Design: `docs/projects/let-em-loose/1871-waiting-on-you-pane-design.md`
//! (D1229) and D1261 for the write flow.
//!
//! The flow is: `board_whoami` (once) must show a credential that may move
//! and comment; `card_get` re-reads the card by its immutable id, and the
//! reply must be that very card (same id and number) with typed tags and an
//! open column, unclaimed, tagged `needs-nano` and not `needs-hands-on` (Done
//! would strip both wait tags and hide the step); a confirm shows exactly what
//! will be sent and sends nothing until Confirm; then `card_move` to Done
//! fenced on the `rev` shown, and only when the board's receipt shows that
//! card in Done, one `card_comment`. The two writes are separate ops,
//! never composed and never retried. The board stays the judge of every one.

use rusty_board_ui::write::{Access, CommentKind, Kind, Settled};
use rusty_board_ui::{Read, Reply, Write};
use rusty_json::Value;
use rusty_term::gui::TabConfirm;

use super::waiting::{CardKey, Line, card_of};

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
    key: CardKey,
    title: String,
    rev: u64,
}

impl Target {
    /// What every call addresses: the card's immutable id, never its number.
    fn id(&self) -> String {
        self.key.id.to_string()
    }

    /// What the person reads.
    fn label(&self) -> String {
        format!("#{}", self.key.number)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Idle,
    /// `board_whoami` is out for this card.
    Access { key: CardKey },
    /// `card_get` is out.
    Card { key: CardKey },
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
        let Some(key) = line.card.clone().filter(|_| line.group.can_dismiss()) else {
            self.note = Some("Only a Choose card can be dismissed".to_owned());
            return None;
        };
        match &self.access {
            Some(a) => self.after_access(a.clone(), key),
            None => {
                self.phase = Phase::Access { key };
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
            title: format!("Dismiss {}?", t.label()),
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

    /// The tab closed: forget a flow that has sent nothing, so a late reply
    /// cannot raise a confirm over a fresh pane. A move already sent stays
    /// tracked and still reports its result.
    pub(crate) fn abandon(&mut self) {
        if matches!(
            self.phase,
            Phase::Access { .. } | Phase::Card { .. } | Phase::Confirm(_)
        ) {
            self.phase = Phase::Idle;
            self.out = None;
        }
    }

    /// The confirm's Dismiss button: the move, fenced on the revision shown.
    pub(crate) fn confirm(&mut self) -> Option<Step> {
        let Phase::Confirm(t) = std::mem::take(&mut self.phase) else {
            return None;
        };
        let write = mv(&t);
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
            Phase::Access { key } => self.accessed(key, reply),
            Phase::Card { key } => self.carded(key, reply),
            Phase::Moving(t) => self.moved_to_done(t, reply),
            Phase::Commenting(t) => {
                self.note = Some(match comment(&t).settle(reply) {
                    Settled::Done => format!("Dismissed {}", t.label()),
                    other => format!(
                        "Moved {} to Done, but the note was not added: {}",
                        t.label(),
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

    fn accessed(&mut self, key: CardKey, reply: &Reply) -> Option<Step> {
        if !reply.ok {
            self.note = Some(format!("Could not check the credential: {}", reply.body));
            return None;
        }
        match Access::parse(&reply.body) {
            Ok(a) => {
                self.access = Some(a.clone());
                self.after_access(a, key)
            }
            Err(e) => {
                self.note = Some(format!("Could not check the credential: {e}"));
                None
            }
        }
    }

    fn after_access(&mut self, a: Access, key: CardKey) -> Option<Step> {
        if !(a.allows(Kind::Move) && a.allows(Kind::Comment)) {
            self.note = Some("This credential cannot move or comment on cards".to_owned());
            return None;
        }
        let id = key.id.to_string();
        self.phase = Phase::Card { key };
        Some(self.step(Call::Read(Read::Card { id })))
    }

    fn carded(&mut self, key: CardKey, reply: &Reply) -> Option<Step> {
        let label = format!("#{}", key.number);
        let fail = |this: &mut Self, why: String| {
            this.note = Some(why);
            None
        };
        if !reply.ok {
            return fail(self, format!("Could not read {label}: {}", reply.body));
        }
        match open_card(&key, &reply.body) {
            Ok((title, rev)) => {
                self.phase = Phase::Confirm(Target { key, title, rev });
                None
            }
            Err(why) => fail(self, format!("{label} {why}")),
        }
    }

    fn moved_to_done(&mut self, t: Target, reply: &Reply) -> Option<Step> {
        match mv(&t).settle(reply) {
            Settled::Done => {
                // The pane reads again whatever the receipt says: the board
                // accepted a move.
                self.moved = true;
                if let Err(why) = receipt(&t, &reply.body) {
                    self.note = Some(format!(
                        "Whether {} was moved is unknown: the board's answer {why}; no note was added, read the card again",
                        t.label()
                    ));
                    return None;
                }
                let c = comment(&t);
                self.phase = Phase::Commenting(t);
                Some(self.step(Call::Write(c)))
            }
            other => {
                self.note = Some(format!("{} not dismissed: {}", t.label(), why(&other)));
                None
            }
        }
    }
}

/// The card object of a `card_get` or `card_move` reply: `{"card": {...}}` or
/// the bare card.
fn card_object(text: &str) -> Result<Value, String> {
    let v = Value::parse(text).map_err(|e| format!("is not JSON ({e})"))?;
    Ok(v.get("card").cloned().unwrap_or(v))
}

/// Reads the card's identity from a reply and checks it is `key`'s card:
/// same id, number and project.
fn same_card(key: &CardKey, c: &Value) -> Result<super::waiting::Card, String> {
    let card = card_of(c, 0).map_err(|e| format!("answer is unusable: {e}"))?;
    let same_project = card.project.as_deref() == Some(key.project.as_str());
    if card.id != key.id || card.number != Some(key.number) || !same_project {
        return Err("answer is for a different card".to_owned());
    }
    Ok(card)
}

/// What a `card_get` reply must show for the confirm: the selected card, open,
/// unclaimed, still waiting on a choice. Returns its title and `rev`.
fn open_card(key: &CardKey, text: &str) -> Result<(String, u64), String> {
    let c = card_object(text)?;
    let card = same_card(key, &c)?;
    let title = c.get("title").and_then(Value::as_str);
    let rev = c.get("rev").and_then(Value::as_u64);
    let (Some(title), Some(rev)) = (title, rev) else {
        return Err("answer has no title or revision to fence on".to_owned());
    };
    let has = |tag: &str| card.tags.iter().any(|t| t == tag);
    if card.column.is_empty() {
        return Err("answer has no column".to_owned());
    }
    // The board always writes `claim` (null when nobody holds the card), so a
    // missing one proves nothing about ownership.
    match c.get("claim") {
        None => return Err("answer does not say whether it is claimed".to_owned()),
        Some(v) if v.is_null() => {}
        Some(v) => {
            return Err(match v.as_str().filter(|w| !w.is_empty()) {
                Some(w) => format!("is claimed by {w}, so it is not dismissed"),
                None => "answer has an unusable claim".to_owned(),
            });
        }
    }
    if card.column == "done" {
        Err("is already Done".to_owned())
    } else if has(HANDS_ON) {
        Err("still needs hands-on work, so it is not dismissed".to_owned())
    } else if !has(NANO) {
        Err("is no longer waiting on a choice".to_owned())
    } else {
        Ok((title.to_owned(), rev))
    }
}

/// The move's receipt must show the intended card in Done at a newer revision
/// than the one confirmed, before a note is added to it: only a move that
/// happened writes a new revision.
fn receipt(t: &Target, text: &str) -> Result<(), String> {
    let c = card_object(text).map_err(|_| "is not a card".to_owned())?;
    let card = same_card(&t.key, &c).map_err(|_| "is not for this card".to_owned())?;
    if card.column != "done" {
        return Err(format!("shows it in {}, not Done", card.column));
    }
    match c.get("rev").and_then(Value::as_u64) {
        Some(rev) if rev > t.rev => Ok(()),
        _ => Err("shows no newer revision than the one confirmed".to_owned()),
    }
}

fn mv(t: &Target) -> Write {
    Write::Move {
        id: t.id(),
        to: "done".to_owned(),
        state: Some(STATE.to_owned()),
        if_rev: t.rev,
    }
}

fn comment(t: &Target) -> Write {
    Write::Comment {
        id: t.id(),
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

    const UUID7: &str = "00000000-0000-4000-8000-000000000007";

    fn card(tags: &str, column: &str, rev: u64) -> String {
        card_with(
            &format!(r#""id":"{UUID7}","number":7,"claim":null"#),
            tags,
            column,
            rev,
        )
    }

    fn card_with(who: &str, tags: &str, column: &str, rev: u64) -> String {
        format!(
            r#"{{"card":{{{who},"rev":{rev},"title":"Pick the colour","project":"p","column":"{column}","tags":[{tags}]}}}}"#
        )
    }

    /// The board's receipt for a move of card 7 to Done.
    fn done() -> String {
        card(r#""needs-nano""#, "done", 6)
    }

    /// The flow up to the card read, with `body` as the board's answer.
    fn read_as(body: &str) -> Dismiss {
        let mut d = Dismiss::default();
        let whoami = d.start(Some(&choose_line())).unwrap();
        let get = d.reply(whoami.token, &ok(ADMIN)).unwrap();
        assert_eq!(d.reply(get.token, &ok(body)), None);
        d
    }

    fn rows(n: u64, tag: &str) -> Vec<CardRow> {
        let json = format!(
            r#"[{{"id":"00000000-0000-4000-8000-0000000000{n:02}","number":{n},"title":"c{n}","rev":1,"project":"p","created_ms":{n},"column":"ready","tags":["{tag}"]}}]"#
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
        assert_eq!(get.call, Call::Read(Read::Card { id: UUID7.into() }));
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
        assert_eq!((id.as_str(), to.as_str(), *if_rev), (UUID7, "done", 5));
        let note = d.reply(mv.token, &ok(&done())).expect("comment");
        let Call::Write(Write::Comment { id, .. }) = &note.call else {
            panic!("{:?}", note.call)
        };
        assert_eq!(id, UUID7, "the note goes to the same immutable id");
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
    fn a_reply_for_another_card_is_never_confirmed() {
        let other_id = r#""id":"00000000-0000-4000-8000-000000000008","number":7,"claim":null"#;
        let other_no = format!(r#""id":"{UUID7}","number":8,"claim":null"#);
        let no_id = r#""number":7,"claim":null"#;
        for who in [other_id, other_no.as_str(), no_id] {
            let d = read_as(&card_with(who, r#""needs-nano""#, "ready", 5));
            assert!(d.panel().is_none() && !d.busy(), "{who}");
            assert!(d.note().is_some(), "{who}");
        }
    }

    #[test]
    fn a_reply_with_missing_or_mistyped_fields_is_never_confirmed() {
        let who = format!(r#""id":"{UUID7}","number":7,"project":"p","claim":null"#);
        let no_claim = card_with(
            &format!(r#""id":"{UUID7}","number":7"#),
            r#""needs-nano""#,
            "ready",
            5,
        );
        let other_project = no_claim.replace(r#""project":"p""#, r#""project":"q""#);
        let other_project = other_project.replace(r#""number":7"#, r#""number":7,"claim":null"#);
        let untyped = format!(
            r#"{{"card":{{{who},"rev":5,"title":"t","column":"ready","tags":["needs-nano",3]}}}}"#
        );
        let no_tags = format!(r#"{{"card":{{{who},"rev":5,"title":"t","column":"ready"}}}}"#);
        let no_column =
            format!(r#"{{"card":{{{who},"rev":5,"title":"t","tags":["needs-nano"]}}}}"#);
        let blank = card(r#""needs-nano""#, "", 5);
        let no_rev =
            format!(r#"{{"card":{{{who},"title":"t","column":"ready","tags":["needs-nano"]}}}}"#);
        for body in [
            untyped,
            no_tags,
            no_column,
            blank,
            no_rev,
            no_claim,
            other_project,
        ] {
            let d = read_as(&body);
            assert!(d.panel().is_none() && !d.busy(), "{body}");
            assert!(d.note().is_some(), "{body}");
        }
    }

    #[test]
    fn a_claimed_card_is_not_dismissed() {
        let who = format!(r#""id":"{UUID7}","number":7,"claim":"claude-cloud#1""#);
        let d = read_as(&card_with(&who, r#""needs-nano""#, "building", 5));
        assert!(d.panel().is_none());
        assert!(
            d.note()
                .is_some_and(|n| n.contains("claimed by claude-cloud#1"))
        );
    }

    #[test]
    fn a_move_receipt_for_another_card_or_column_sends_no_comment() {
        let wrong_id = card_with(
            r#""id":"00000000-0000-4000-8000-000000000008","number":7"#,
            "",
            "done",
            6,
        );
        let no_rev = format!(
            r#"{{"card":{{"id":"{UUID7}","number":7,"project":"p","column":"done","tags":[]}}}}"#
        );
        for body in [
            "{}".to_owned(),
            wrong_id,
            card(r#""needs-nano""#, "ready", 6),
            card("", "done", 5),
            card("", "done", 4),
            no_rev,
            done().replace(r#""project":"p""#, r#""project":"q""#),
        ] {
            let mut d = Dismiss::default();
            to_confirm(&mut d);
            let mv = d.confirm().unwrap();
            assert_eq!(d.reply(mv.token, &ok(&body)), None, "{body}");
            assert!(
                d.note().is_some_and(|n| n.contains("no note was added")),
                "{body}"
            );
            assert!(d.take_moved(), "the board accepted a move: read again");
            assert!(!d.busy());
        }
    }

    #[test]
    fn an_unreadable_move_answer_is_an_unknown_outcome_with_no_comment() {
        let mut d = Dismiss::default();
        to_confirm(&mut d);
        let mv = d.confirm().unwrap();
        assert_eq!(d.reply(mv.token, &ok("not json")), None);
        assert!(d.note().is_some_and(|n| n.contains("unknown")));
        assert!(!d.take_moved() && !d.busy());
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
        let note = d.reply(mv.token, &ok(&done())).unwrap();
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

    #[test]
    fn closing_during_the_card_read_drops_the_late_reply() {
        let mut d = Dismiss::default();
        let whoami = d.start(Some(&choose_line())).unwrap();
        let get = d.reply(whoami.token, &ok(ADMIN)).unwrap();
        d.abandon();
        assert!(!d.busy());
        let body = card(r#""needs-nano""#, "ready", 5);
        assert_eq!(d.reply(get.token, &ok(&body)), None);
        assert!(d.panel().is_none(), "no confirm over a fresh pane");
    }

    #[test]
    fn closing_with_the_confirm_up_cancels_it() {
        let mut d = read_as(&card(r#""needs-nano""#, "ready", 5));
        assert!(d.panel().is_some());
        d.abandon();
        assert!(d.panel().is_none() && !d.busy());
    }

    #[test]
    fn a_move_already_sent_survives_a_close_and_still_reports() {
        let mut d = read_as(&card(r#""needs-nano""#, "ready", 5));
        let mv = d.confirm().unwrap();
        d.abandon();
        assert!(d.busy(), "the move is still tracked");
        let next = d.reply(mv.token, &ok(&done()));
        assert!(next.is_some(), "the receipt goes on to the note");
    }
}
