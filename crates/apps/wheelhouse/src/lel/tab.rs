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
#![cfg_attr(not(test), expect(dead_code))] // wired by the tab shell in a later slice (#1416)

use super::act::{Act, Answer, Confirm, Request, answer};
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
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Browse,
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
    pub(crate) fn confirm(&self) -> Option<&Confirm> {
        match &self.phase {
            Phase::Review { confirm, .. } => confirm.as_ref(),
            _ => None,
        }
    }

    /// The board's reply to the dry run, while a previewed decision awaits [`Key::Confirm`].
    pub(crate) fn preview_text(&self) -> Option<&str> {
        match &self.phase {
            Phase::Review { preview, .. } => Some(preview),
            _ => None,
        }
    }

    /// Whether Approve on the selected decision ends in the D58 confirm:
    /// only an irreversible claim does; the rest have no preview a hosting
    /// window can show yet.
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
            (Phase::Review { .. }, Key::Reject(why)) => {
                self.phase = Phase::Browse;
                let call = self.preview(Act::Reject(why));
                self.reject_now = call.is_some();
                call
            }
            (Phase::Review { .. }, _) => None,
            (Phase::Browse, Key::Up) => self.step(-1),
            (Phase::Browse, Key::Down) => self.step(1),
            (Phase::Browse, Key::Refresh) => self.read(),
            (Phase::Browse, Key::Approve) => self.preview(Act::Approve),
            (Phase::Browse, Key::Reject(why)) => self.preview(Act::Reject(why)),
            (Phase::Browse, Key::Choose(id)) => self.preview(Act::Choose(id)),
            (Phase::Browse, Key::Confirm | Key::Cancel) => None,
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
            Answer::Stale(why) => {
                self.note = Some(why);
                self.read()
            }
            Answer::Refused(why) => {
                self.note = Some(why);
                None
            }
        }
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
        // A reply to the real call is not mistaken for a preview.
        assert_eq!(t.acted(true, DRY), None);
        assert!(!t.reviewing());
        assert!(
            t.note().is_some(),
            "a dry-run shape for a real call is a refusal"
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
}
