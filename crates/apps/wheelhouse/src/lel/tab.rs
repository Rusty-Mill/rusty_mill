//! LEL tab controller (card #1416, slice 6): the inbox list and the
//! preview-then-confirm flow of an action, as one state machine.
//!
//! Pure: no pixels and no I/O. It never reads the board. A key returns the
//! [`Call`] the shell must make (through `rusty_mill_board --call`, never a
//! token in the GUI), and the shell feeds the reply back with [`Tab::loaded`]
//! or [`Tab::acted`]. A decision always goes as a dry run first, then waits
//! for [`Key::Confirm`]; a stale `rev` re-reads the inbox and never retries
//! (D173). At most one call is in flight: keys wait for its reply, and a
//! reply that does not match the phase is dropped, so a late read can never
//! reset a pending decision and a preview can authorize only its own request. Not here: the claims map and spend meter, which need the task's id
//! (a later slice).

use super::act::{Act, Answer, Confirm, Panel, Request, answer};
use super::inbox::List;
use super::{Row, parse};

/// What the shell must ask the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Call {
    /// `inbox_list`; the reply goes to [`Tab::loaded`].
    Inbox,
    /// `inbox_act` with these JSON arguments; the reply goes to [`Tab::acted`].
    Act(String),
}

/// A key the tab understands, already mapped from the window's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Key {
    Up,
    Down,
    /// Approve the selection (the window sends [`Key::Decide`]).
    #[cfg_attr(not(test), expect(dead_code))]
    // kept for the view (#1416); the popover has the text
    Approve,
    /// With the reason a whole-task stop needs.
    Reject(Option<String>),
    /// Keep this candidate (claim id).
    Choose(u64),
    /// Send the previewed decision for real.
    Confirm,
    /// Leave the preview without sending.
    Cancel,
    Refresh,
    /// The window's Approve key: Approve, or the pick of a candidate on a taste call.
    Decide,
    /// Typed text for the reason of a whole-task Reject.
    Type(String),
    /// Delete the last typed character.
    Erase,
    /// Send the typed reason.
    Submit,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Browse,
    /// A taste call: the human picks a candidate. No call is out.
    Choosing,
    /// A whole-task Reject: the human types the reason it needs.
    Reason(String),
    /// A preview is out; keys wait for its reply.
    Previewing {
        req: Request,
        confirm: Option<Confirm>,
    },
    /// The real call is out; keys wait for its reply.
    Applying(Request),
    /// An inbox read is out; keys wait for its reply.
    Reading,
    /// The preview is shown; [`Key::Confirm`] sends it.
    Review {
        req: Request,
        confirm: Option<Confirm>,
        /// The board's own reply to the dry run, for the view to show.
        preview: String,
    },
}

/// The open tab.
#[derive(Debug, Default)]
pub(crate) struct Tab {
    rows: Vec<Row>,
    list: List,
    phase: Phase,
    note: Option<String>,
    /// A Reject pressed in the D58 confirm: its dry run applies at once, the
    /// human having decided (no second confirm for a reject).
    reject_now: bool,
}

impl Tab {
    /// The inbox list with its selection.
    pub(crate) fn list(&self) -> &List {
        &self.list
    }

    /// The last thing worth telling the human: a refusal, a stale read, an error.
    pub(crate) fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// The D58 confirm to show while a previewed Approve awaits [`Key::Confirm`].
    #[cfg_attr(not(test), expect(dead_code))] // kept for the view (#1416); the popover has the text
    pub(crate) fn confirm(&self) -> Option<&Confirm> {
        match &self.phase {
            Phase::Review { confirm, .. } => confirm.as_ref(),
            _ => None,
        }
    }

    /// The popover to show now: the D58 confirm, a reversible Approve's, a Choose's, or the pick.
    pub(crate) fn panel(&self) -> Option<Panel> {
        let row = self.selected_row()?;
        match &self.phase {
            Phase::Choosing => Some(Panel::choice(row)),
            Phase::Review {
                confirm: Some(c), ..
            } => Some(Panel::of(c)),
            Phase::Review { req, .. } => match req.act() {
                Act::Approve => Some(Panel::reversible(row)),
                Act::Choose(id) => Some(Panel::chosen(row, *id)),
                Act::Reject(_) => None,
            },
            _ => None,
        }
    }

    /// Whether the tab takes typed text: the reason of a whole-task Reject.
    pub(crate) fn captures_text(&self) -> bool {
        matches!(self.phase, Phase::Reason(_))
    }

    /// The board's reply to the dry run, while a previewed decision awaits [`Key::Confirm`].
    #[cfg_attr(not(test), expect(dead_code))] // kept for the view (#1416); the popover has the text
    pub(crate) fn preview_text(&self) -> Option<&str> {
        match &self.phase {
            Phase::Review { preview, .. } => Some(preview),
            _ => None,
        }
    }

    /// Whether Approve on the selected decision ends in the D58 confirm:
    /// only an irreversible claim does; the rest have no preview a hosting
    /// window can show yet.
    #[cfg(test)]
    pub(crate) fn approve_confirms(&self) -> bool {
        self.selected_row()
            .is_some_and(|row| Confirm::approve(row).is_some())
    }

    /// Whether a previewed decision awaits [`Key::Confirm`].
    pub(crate) fn reviewing(&self) -> bool {
        matches!(self.phase, Phase::Review { .. })
    }

    /// Takes an `inbox_list` reply. A bad one keeps the list on screen and says why.
    /// A reply that arrives while a decision is pending or being previewed is
    /// dropped: it cannot be the read this tab asked for.
    pub(crate) fn loaded(&mut self, reply: Result<&str, &str>) {
        if !matches!(self.phase, Phase::Browse | Phase::Reading) {
            return;
        }
        match reply
            .map_err(str::to_owned)
            .and_then(|t| parse(t).map_err(|e| e.to_string()))
        {
            Ok(rows) => {
                self.list = List::new(&rows, Some(&self.list));
                self.rows = rows;
                self.note = None;
            }
            Err(why) => self.note = Some(why),
        }
        // The read is over, whether or not it could be shown: keys work again.
        self.phase = Phase::Browse;
    }

    /// A key. Returns the call to make, if any.
    pub(crate) fn key(&mut self, key: Key) -> Option<Call> {
        match (&self.phase, key) {
            (Phase::Previewing { .. } | Phase::Applying(_) | Phase::Reading, _) => None,
            (Phase::Review { req, .. }, Key::Confirm) => {
                let req = req.apply();
                let call = Call::Act(req.args());
                self.phase = Phase::Applying(req);
                Some(call)
            }
            (Phase::Review { .. }, Key::Cancel) => {
                self.phase = Phase::Browse;
                None
            }
            (Phase::Review { .. }, Key::Reject(why)) => self.reject(why),
            (Phase::Review { .. }, _) => None,
            (Phase::Choosing, Key::Cancel) => {
                self.phase = Phase::Browse;
                None
            }
            (Phase::Choosing, Key::Reject(why)) => self.reject(why),
            (Phase::Choosing, Key::Choose(id)) => {
                self.phase = Phase::Browse;
                self.preview(Act::Choose(id))
            }
            (Phase::Choosing, _) => None,
            (Phase::Reason(_), Key::Cancel) => {
                self.phase = Phase::Browse;
                self.note = None;
                None
            }
            (Phase::Reason(text), Key::Type(more)) => {
                let text = format!("{text}{more}");
                self.ask_reason(text)
            }
            (Phase::Reason(text), Key::Erase) => {
                let mut text = text.clone();
                text.pop();
                self.ask_reason(text)
            }
            (Phase::Reason(text), Key::Submit) if text.trim().is_empty() => {
                let text = text.clone();
                self.ask_reason(text)
            }
            (Phase::Reason(text), Key::Submit) => {
                let reason = text.clone();
                self.phase = Phase::Browse;
                let call = self.preview(Act::Reject(Some(reason)));
                self.reject_now = call.is_some();
                call
            }
            (Phase::Reason(_), _) => None,
            (Phase::Browse, Key::Up) => self.step(-1),
            (Phase::Browse, Key::Down) => self.step(1),
            (Phase::Browse, Key::Refresh) => self.read(),
            (Phase::Browse, Key::Approve) => self.preview(Act::Approve),
            (Phase::Browse, Key::Decide) if self.has_candidates() => {
                self.phase = Phase::Choosing;
                self.note = None;
                None
            }
            (Phase::Browse, Key::Decide) => self.preview(Act::Approve),
            (Phase::Browse, Key::Reject(why)) => self.preview(Act::Reject(why)),
            (Phase::Browse, Key::Choose(id)) => self.preview(Act::Choose(id)),
            (Phase::Browse, Key::Confirm | Key::Cancel) => None,
            (Phase::Browse, Key::Type(_) | Key::Erase | Key::Submit) => None,
        }
    }

    /// Show `said` as the note (the outcome of a decision that landed while the tab was hidden).
    pub(crate) fn tell(&mut self, said: String) {
        self.note = Some(said);
    }

    /// What to tell Nano of the `inbox_act` reply that landed after the tab was
    /// hidden. It follows nothing up: a dry run that came back is not sent on
    /// (Nano left; the decision is to be made again) and nothing is resent.
    pub(crate) fn landed(self, ok: bool, body: &str) -> String {
        match self.phase {
            Phase::Applying(req) => match answer(&req, ok, body) {
                Answer::Done => "Decision sent.".into(),
                // The board's own word: the decision did not apply.
                Answer::Stale(why) | Answer::Refused(why) => format!("Not sent: {why}"),
                // Lost, timed out or unreadable: it may have applied, so never say
                // it is safe to decide again (#2717's `Answer::Unknown`).
                Answer::Unknown(why) => format!("{why} Check the inbox before deciding again."),
                // A real send answered with a preview is no confirmation either.
                Answer::Previewed => {
                    "Unknown: the board did not confirm the decision. Check the inbox before deciding again."
                        .into()
                }
            },
            _ => {
                "Nothing sent: you left the tab before the preview came back. Decide again.".into()
            }
        }
    }

    /// Takes an `inbox_act` reply. Returns [`Call::Inbox`] when the list must be re-read.
    pub(crate) fn acted(&mut self, ok: bool, body: &str) -> Option<Call> {
        let (req, shown) = match std::mem::take(&mut self.phase) {
            Phase::Previewing { req, confirm } => (req, Some(confirm)),
            Phase::Applying(req) => (req, None),
            other => {
                self.phase = other;
                return None;
            }
        };
        let previewed = answer(&req, ok, body);
        if previewed != Answer::Previewed {
            self.reject_now = false;
        }
        match previewed {
            Answer::Previewed if std::mem::take(&mut self.reject_now) => {
                let req = req.apply();
                let call = Call::Act(req.args());
                self.phase = Phase::Applying(req);
                Some(call)
            }
            Answer::Previewed => {
                let confirm = shown.flatten();
                let preview = body.to_owned();
                self.phase = Phase::Review {
                    req,
                    confirm,
                    preview,
                };
                None
            }
            Answer::Done => {
                self.note = None;
                self.read()
            }
            Answer::Stale(why) | Answer::Unknown(why) => {
                self.note = Some(why);
                self.read()
            }
            Answer::Refused(why) => {
                self.note = Some(why);
                None
            }
        }
    }

    fn has_candidates(&self) -> bool {
        self.selected_row()
            .is_some_and(|r| !r.candidates.is_empty())
    }

    /// Reject from a popover. A whole-task stop first asks for its reason.
    fn reject(&mut self, why: Option<String>) -> Option<Call> {
        if self.selected_row().is_some_and(|r| r.task_level) && why.is_none() {
            return self.ask_reason(String::new());
        }
        self.phase = Phase::Browse;
        let call = self.preview(Act::Reject(why));
        self.reject_now = call.is_some();
        call
    }

    /// Shows the reason typed so far (as the note) and keeps asking for more.
    fn ask_reason(&mut self, text: String) -> Option<Call> {
        self.note = Some(format!(
            "Reason for the stop: {text}_  (Enter sends, Esc cancels)"
        ));
        self.phase = Phase::Reason(text);
        None
    }

    fn selected_row(&self) -> Option<&Row> {
        let id = &self.list.selected()?.id;
        self.rows.iter().find(|r| &r.id == id)
    }

    /// Asks for the inbox; keys wait until it answers.
    fn read(&mut self) -> Option<Call> {
        self.phase = Phase::Reading;
        Some(Call::Inbox)
    }

    fn step(&mut self, delta: isize) -> Option<Call> {
        self.list.step(delta);
        None
    }

    fn preview(&mut self, act: Act) -> Option<Call> {
        let row = self.selected_row()?.clone();
        match Request::preview(&row, act.clone()) {
            Ok(req) => {
                self.note = None;
                let call = Call::Act(req.args());
                let confirm = if matches!(act, Act::Approve) {
                    Confirm::approve(&row)
                } else {
                    None
                };
                self.phase = Phase::Previewing { req, confirm };
                Some(call)
            }
            Err(refusal) => {
                self.note = Some(format!("{refusal:?}"));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INBOX: &str = include_str!("testdata/lel_inbox.json");
    const DRY: &str = r#"{"dry_run":{"step":{"verb":"claim","args":[]},"response":{"Accepted":"Ok"},"events":[],"then":[]}}"#;
    const DONE: &str = r#"{"outcome":"Done"}"#;

    fn tab() -> Tab {
        let mut t = Tab::default();
        t.loaded(Ok(INBOX));
        t
    }

    fn args(call: Option<Call>) -> String {
        match call {
            Some(Call::Act(a)) => a,
            other => panic!("expected an act call, got {other:?}"),
        }
    }

    #[test]
    fn loads_and_moves_the_selection() {
        let mut t = tab();
        assert_eq!(t.list().items().len(), 3);
        assert_eq!(
            t.list().selected().map(|i| i.id.as_str()),
            Some("T1/msg:12/3")
        );
        assert_eq!(t.key(Key::Down), None);
        assert_eq!(
            t.list().selected().map(|i| i.id.as_str()),
            Some("T2/msg:20/5")
        );
        assert_eq!(t.key(Key::Up), None);
        assert_eq!(
            t.list().selected().map(|i| i.id.as_str()),
            Some("T1/msg:12/3")
        );
        assert_eq!(t.key(Key::Refresh), Some(Call::Inbox));
    }

    #[test]
    fn only_an_irreversible_selection_approves_into_the_confirm() {
        let mut t = tab();
        assert!(t.approve_confirms(), "T1 is irreversible");
        t.key(Key::Down);
        assert!(!t.approve_confirms(), "T2 can be undone");
        t.key(Key::Down);
        assert!(!t.approve_confirms(), "T3 does not say");
    }

    #[test]
    fn a_bad_read_keeps_the_list_and_says_why() {
        let mut t = tab();
        t.loaded(Ok("not json"));
        assert_eq!(t.list().items().len(), 3);
        assert!(t.note().is_some());
        t.loaded(Err("HTTP 401"));
        assert_eq!(t.note(), Some("HTTP 401"));
        t.loaded(Ok(INBOX));
        assert_eq!(t.note(), None);
    }

    #[test]
    fn an_irreversible_approve_previews_then_confirms_then_rereads() {
        let mut t = tab();
        let a = args(t.key(Key::Approve));
        assert!(a.contains("\"dry_run\":true"), "{a}");
        assert_eq!(t.key(Key::Down), None, "keys wait for the reply");
        assert_eq!(t.acted(true, DRY), None);
        assert!(t.reviewing());
        assert!(t.confirm().is_some(), "D58: an irreversible claim confirms");
        let a = args(t.key(Key::Confirm));
        assert!(
            a.contains("\"dry_run\":false") && a.contains("\"rev\":41"),
            "{a}"
        );
        assert_eq!(t.acted(true, DONE), Some(Call::Inbox));
        assert!(!t.reviewing());
    }

    #[test]
    fn reject_in_the_confirm_drops_the_claim_after_its_own_dry_run() {
        let mut t = tab();
        args(t.key(Key::Approve));
        t.acted(true, DRY);
        let a = args(t.key(Key::Reject(None)));
        assert!(
            a.contains("\"reject\"") && a.contains("\"dry_run\":true"),
            "{a}"
        );
        assert!(t.confirm().is_none(), "no second confirm for a reject");
        // The reject's dry run applies at once.
        let a = args(t.acted(true, DRY));
        assert!(
            a.contains("\"reject\"") && a.contains("\"dry_run\":false"),
            "{a}"
        );
        assert_eq!(t.acted(true, DONE), Some(Call::Inbox));
    }

    #[test]
    fn a_refused_reject_dry_run_does_not_leave_the_next_one_to_apply() {
        let mut t = tab();
        args(t.key(Key::Approve));
        t.acted(true, DRY);
        args(t.key(Key::Reject(None)));
        assert_eq!(t.acted(false, "no"), None);
        args(t.key(Key::Approve));
        assert_eq!(
            t.acted(true, DRY),
            None,
            "an approve still waits for its confirm"
        );
        assert!(t.reviewing());
    }

    #[test]
    fn cancel_sends_nothing() {
        let mut t = tab();
        args(t.key(Key::Approve));
        t.acted(true, DRY);
        assert_eq!(t.key(Key::Cancel), None);
        assert!(!t.reviewing());
        assert_eq!(
            t.key(Key::Confirm),
            None,
            "nothing to confirm after a cancel"
        );
    }

    #[test]
    fn a_stale_rev_rereads_and_never_retries() {
        let mut t = tab();
        args(t.key(Key::Approve));
        let stale = "stale_rev: T1/msg:12/3 is at rev 42, not 41";
        assert_eq!(t.acted(false, stale), Some(Call::Inbox));
        assert_eq!(t.note(), Some(stale));
        assert!(!t.reviewing());
    }

    #[test]
    fn a_timed_out_send_says_unknown_and_rereads_once_without_resending() {
        let mut t = tab();
        args(t.key(Key::Approve));
        assert!(
            t.acted(true, r#"{"dry_run":{"response":{"Accepted":"Ok"}}}"#)
                .is_none()
        );
        let sent = t.key(Key::Confirm);
        assert!(matches!(sent, Some(Call::Act(_))));
        let next = t.acted(false, "The board did not answer in time");
        assert_eq!(next, Some(Call::Inbox));
        assert!(t.note().is_some_and(|n| n.contains("Outcome unknown")));
        // The read is in flight: nothing else goes out.
        assert_eq!(t.key(Key::Decide), None);
    }

    #[test]
    fn an_ambiguous_successful_send_rereads_once_without_resending() {
        for body in [
            "not json",
            r#"{"outcome":"#,
            r#"{"outcome":"Maybe"}"#,
            r#"{"recorded":{"card":{},"settled":"unknown"}}"#,
        ] {
            let mut t = tab();
            args(t.key(Key::Approve));
            assert!(
                t.acted(true, r#"{"dry_run":{"response":{"Accepted":"Ok"}}}"#)
                    .is_none()
            );
            assert!(matches!(t.key(Key::Confirm), Some(Call::Act(_))));
            assert_eq!(t.acted(true, body), Some(Call::Inbox), "{body}");
            assert!(
                t.note().is_some_and(|n| n.contains("Outcome unknown")),
                "{body}"
            );
            assert_eq!(t.key(Key::Decide), None, "{body}");
        }
    }

    #[test]
    fn a_refusal_is_shown_and_asks_nothing_more() {
        let mut t = tab();
        args(t.key(Key::Approve));
        assert_eq!(t.acted(false, "DepClosed: a dependency closed"), None);
        assert_eq!(t.note(), Some("DepClosed: a dependency closed"));
    }

    #[test]
    fn actions_that_do_not_fit_the_row_send_nothing() {
        let mut t = tab();
        // A taste call cannot be approved, only chosen.
        t.key(Key::Down);
        assert_eq!(t.key(Key::Approve), None);
        assert!(t.note().is_some());
        let a = args(t.key(Key::Choose(21)));
        assert!(a.contains("\"chosen\":21"), "{a}");
        // A whole-task stop needs a reason to reject.
        let mut t = tab();
        t.key(Key::Down);
        t.key(Key::Down);
        assert_eq!(t.key(Key::Reject(None)), None);
        assert!(t.note().is_some());
    }

    #[test]
    fn a_reply_with_no_call_out_is_ignored() {
        let mut t = tab();
        assert_eq!(t.acted(true, DONE), None);
        assert!(!t.reviewing());
    }

    #[test]
    fn an_empty_inbox_has_nothing_to_act_on() {
        let mut t = Tab::default();
        t.loaded(Ok("[]"));
        assert_eq!(t.key(Key::Approve), None);
        assert!(t.list().items().is_empty());
    }

    #[test]
    fn a_late_read_cannot_reset_a_pending_preview() {
        let mut t = tab();
        // Refresh goes out; nothing else may start until it answers.
        assert_eq!(t.key(Key::Refresh), Some(Call::Inbox));
        assert_eq!(t.key(Key::Approve), None, "keys wait for the read");
        t.loaded(Ok(INBOX));
        // A preview is out for the first row; a second read must not be possible.
        args(t.key(Key::Approve));
        assert_eq!(t.key(Key::Refresh), None);
        // A stray read reply is dropped and does not reset the phase.
        t.loaded(Ok(INBOX));
        assert_eq!(t.key(Key::Down), None, "still waiting for the preview");
        assert_eq!(t.acted(true, DRY), None);
        assert!(
            t.reviewing(),
            "the preview reply still lands on its request"
        );
        // And a read reply while reviewing does not drop the review.
        t.loaded(Ok("[]"));
        assert!(t.reviewing());
        assert_eq!(t.list().items().len(), 3);
    }

    #[test]
    fn a_preview_cannot_authorize_another_action() {
        let mut t = tab();
        let first = args(t.key(Key::Approve));
        t.acted(true, DRY);
        // No second action can start while the first awaits its confirm.
        assert_eq!(t.key(Key::Approve), None);
        assert_eq!(t.key(Key::Refresh), None);
        // Confirm sends the exact request that was previewed.
        let sent = args(t.key(Key::Confirm));
        assert_eq!(sent, first.replace("\"dry_run\":true", "\"dry_run\":false"));
        // A reply to the real call is not mistaken for a preview: the send
        // may have committed, so the outcome is unknown and the inbox re-read.
        assert_eq!(t.acted(true, DRY), Some(Call::Inbox));
        assert!(!t.reviewing());
        assert!(
            t.note().is_some_and(|n| n.contains("Outcome unknown")),
            "a dry-run shape for a real call is unknown"
        );
    }

    #[test]
    fn the_boards_own_preview_is_kept_for_the_view() {
        let mut t = tab();
        assert_eq!(t.preview_text(), None);
        args(t.key(Key::Approve));
        t.acted(true, DRY);
        assert_eq!(t.preview_text(), Some(DRY));
        t.key(Key::Cancel);
        assert_eq!(t.preview_text(), None);
    }

    #[test]
    fn a_finished_decision_waits_for_its_reread() {
        let mut t = tab();
        args(t.key(Key::Approve));
        t.acted(true, DRY);
        args(t.key(Key::Confirm));
        assert_eq!(t.acted(true, DONE), Some(Call::Inbox));
        assert_eq!(t.key(Key::Approve), None, "keys wait for the re-read");
        t.loaded(Ok(INBOX));
        assert!(t.key(Key::Approve).is_some());
    }

    #[test]
    fn a_failed_read_releases_the_wait() {
        let mut t = tab();
        assert_eq!(t.key(Key::Refresh), Some(Call::Inbox));
        t.loaded(Err("HTTP 502"));
        assert_eq!(t.note(), Some("HTTP 502"));
        assert_eq!(t.list().items().len(), 3, "the list stays");
        assert_eq!(t.key(Key::Refresh), Some(Call::Inbox), "retry is possible");
        t.loaded(Ok("not json"));
        assert!(t.note().is_some());
        assert!(
            t.key(Key::Approve).is_some(),
            "keys work after a malformed reply"
        );
    }

    // Card #1869: Reject, Choose and a reversible Approve from the window.

    #[test]
    fn a_reversible_approve_previews_then_shows_its_own_confirm() {
        let mut t = tab();
        t.key(Key::Down);
        t.key(Key::Down);
        let a = args(t.key(Key::Decide));
        assert!(
            a.contains("\"approve\"") && a.contains("\"dry_run\":true"),
            "{a}"
        );
        assert!(t.acted(true, DRY).is_none());
        let p = t.panel().expect("a confirm for a reversible approve too");
        assert!(p.title.starts_with("Approve the"), "{}", p.title);
        assert!(!p.body.contains("irrevers"), "{}", p.body);
        let a = args(t.key(Key::Confirm));
        assert!(a.contains("\"dry_run\":false"), "{a}");
        assert_eq!(t.acted(true, DONE), Some(Call::Inbox));
    }

    #[test]
    fn a_taste_call_asks_which_candidate_then_confirms_it() {
        let mut t = tab();
        t.key(Key::Down);
        assert_eq!(t.key(Key::Decide), None, "nothing is sent before a pick");
        let p = t.panel().expect("the pick");
        assert_eq!(p.buttons.len(), 4, "cancel, two candidates, reject");
        assert_eq!(p.buttons[1].1, "Choose Two columns");
        let a = args(t.key(Key::Choose(21)));
        assert!(
            a.contains("\"chosen\":21") && a.contains("\"dry_run\":true"),
            "{a}"
        );
        t.acted(true, DRY);
        assert!(
            t.panel()
                .expect("keep it?")
                .title
                .starts_with("Keep Two columns")
        );
        let a = args(t.key(Key::Confirm));
        assert!(
            a.contains("\"chosen\":21") && a.contains("\"dry_run\":false"),
            "{a}"
        );
    }

    #[test]
    fn leaving_the_pick_sends_nothing() {
        let mut t = tab();
        t.key(Key::Down);
        t.key(Key::Decide);
        assert_eq!(t.key(Key::Cancel), None);
        assert!(t.panel().is_none() && !t.reviewing());
    }

    #[test]
    fn a_whole_task_reject_types_its_reason_then_goes_dry_run_first() {
        let mut t = tab();
        t.key(Key::Down);
        t.key(Key::Down);
        args(t.key(Key::Decide));
        t.acted(true, DRY);
        assert_eq!(t.key(Key::Reject(None)), None, "asks for the reason first");
        assert!(t.captures_text());
        assert_eq!(t.key(Key::Submit), None, "a blank reason sends nothing");
        assert!(t.captures_text(), "and keeps asking");
        t.key(Key::Type("too ris".to_owned()));
        t.key(Key::Erase);
        t.key(Key::Type("ky".to_owned()));
        assert!(
            t.note().is_some_and(|n| n.contains("too riky")),
            "{:?}",
            t.note()
        );
        let a = args(t.key(Key::Submit));
        assert!(
            a.contains("\"reject\"") && a.contains("too riky") && a.contains("\"dry_run\":true"),
            "{a}"
        );
        let a = args(t.acted(true, DRY));
        assert!(
            a.contains("too riky") && a.contains("\"dry_run\":false"),
            "{a}"
        );
    }

    #[test]
    fn leaving_the_reason_sends_nothing() {
        let mut t = tab();
        t.key(Key::Down);
        t.key(Key::Down);
        t.key(Key::Decide);
        t.acted(true, DRY);
        t.key(Key::Reject(None));
        assert_eq!(t.key(Key::Cancel), None);
        assert!(!t.captures_text() && t.note().is_none());
    }
}
