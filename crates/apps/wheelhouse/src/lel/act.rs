//! LEL tab decisions (card #1416, slice 4): Approve, Reject and Choose.
//!
//! Pure view model, no UI and no I/O. It builds the `inbox_act` arguments
//! (the displayed `rev` is the fence, a `dry_run` always goes first, D173),
//! the D58 confirm, and reads the answer. A stale `rev` is refused and
//! re-read, never retried: the escalation may have moved, so the human looks
//! again. Nothing here launches a build: "Try both builds" only lays the
//! candidates side by side (Q43 interim, D222).

use rusty_board_ui::Reply;
use rusty_json::Value;

use super::{Claim, Row};

/// What the human decides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Act {
    /// Accept the claim as shown.
    Approve,
    /// Drop it. A whole-task stop needs a reason.
    Reject(Option<String>),
    /// Taste call: keep this candidate (claim id), drop the others.
    Choose(u64),
}

/// Why an action cannot be sent at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Rejecting a whole-task stop needs a non-blank reason.
    NeedsReason,
    /// Choose names a claim that is not one of the row's candidates.
    NotACandidate(u64),
    /// Choose on a row with no candidates.
    NothingToChoose,
    /// Approve on a taste call: it must name a candidate.
    ChooseInstead,
}

/// One `inbox_act` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Request {
    id: String,
    rev: u64,
    act: Act,
    dry_run: bool,
}

impl Request {
    /// The preview of `act` on `row`, at the revision the human is looking at.
    ///
    /// # Errors
    /// [`Refusal`] when the action does not fit the row; nothing is sent.
    pub(crate) fn preview(row: &Row, act: Act) -> Result<Self, Refusal> {
        let act = match act {
            Act::Reject(r) if row.task_level => Act::Reject(Some(
                r.filter(|s| !s.trim().is_empty())
                    .ok_or(Refusal::NeedsReason)?,
            )),
            Act::Reject(_) => Act::Reject(None),
            Act::Choose(_) if row.candidates.is_empty() => return Err(Refusal::NothingToChoose),
            Act::Choose(id) if !row.candidates.iter().any(|c| c.id == id) => {
                return Err(Refusal::NotACandidate(id));
            }
            Act::Approve if !row.candidates.is_empty() => return Err(Refusal::ChooseInstead),
            a => a,
        };
        Ok(Self {
            id: row.id.clone(),
            rev: row.rev,
            act,
            dry_run: true,
        })
    }

    /// The same decision for real, once the human has seen the preview. Same id
    /// and the same `rev`: a changed escalation is fenced, never re-fenced here.
    pub(crate) fn apply(&self) -> Self {
        Self {
            dry_run: false,
            ..self.clone()
        }
    }

    /// What this call decides.
    pub(crate) fn act(&self) -> &Act {
        &self.act
    }

    /// Whether this call writes nothing.
    #[cfg_attr(not(test), expect(dead_code))] // kept for the view (#1416); the popover has the text
    pub(crate) fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    /// The `inbox_act` arguments as JSON text.
    pub(crate) fn args(&self) -> String {
        let head = format!(
            "{{\"id\":{},\"rev\":{},\"dry_run\":{}",
            quote(&self.id),
            self.rev,
            self.dry_run
        );
        let tail = match &self.act {
            Act::Approve => ",\"action\":\"approve\"".to_owned(),
            Act::Reject(None) => ",\"action\":\"reject\"".to_owned(),
            Act::Reject(Some(r)) => format!(",\"action\":\"reject\",\"reason\":{}", quote(r)),
            Act::Choose(c) => format!(",\"action\":\"choose\",\"chosen\":{c}"),
        };
        format!("{head}{tail}}}")
    }
}

/// A JSON string literal.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What the host said to an `inbox_act`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answer {
    /// A dry run: the host's one-line plan is ready to show ("Dry run attached").
    Previewed,
    /// The decision was recorded.
    Done,
    /// The escalation moved on: re-read the inbox, show it again, do not resend.
    Stale(String),
    /// A real send failed with its outcome unknown (timeout, lost pipe, 5xx):
    /// the board may have applied it. Re-read the inbox, say so, do not resend.
    Unknown(String),
    /// Refused for another reason; shown in the host's words.
    Refused(String),
}

/// The client's text for a moved escalation: the bare `stale_rev: ...` or the
/// client's `inbox_act: HTTP 409: stale_rev: ...`.
fn is_stale(body: &str) -> bool {
    body.starts_with("stale_rev") || body.contains(": stale_rev")
}

/// A reply that does not show whether the write happened. A dry run wrote
/// nothing, so it is only refused; a real send may have been committed, so it
/// is unknown: re-read, never resend.
fn unsure(req: &Request, why: &str) -> Answer {
    if req.dry_run {
        return Answer::Refused(why.to_owned());
    }
    Answer::Unknown(format!("Outcome unknown, re-reading the inbox: {why}"))
}

/// Reads the host's reply. `ok` is whether the call succeeded. A failed call
/// carries the host's text (`stale_rev: ...` for a moved escalation). A
/// successful call can still hold BBP's own refusal (`dry_run.response.Rejected`,
/// `outcome.Refused`, `remediated.outcome.Refused`), so the body is read before
/// anything is called done; a body of an unknown shape is never a success: a
/// dry run is refused, a real send is unknown (it may have been committed).
pub(crate) fn answer(req: &Request, ok: bool, body: &str) -> Answer {
    if !ok {
        return match () {
            () if is_stale(body) => Answer::Stale(body.to_owned()),
            () if Reply::failed(body).outcome_unknown() => unsure(req, body),
            () => Answer::Refused(body.to_owned()),
        };
    }
    let Ok(v) = Value::parse(body) else {
        return unsure(req, "the reply was not readable");
    };
    let refusal = |r: Option<&Value>| {
        let r = r?;
        let code = r.get("code")?.as_str()?;
        let detail = r.get("detail").and_then(Value::as_str).unwrap_or("");
        Some(if code == "StaleRev" {
            Answer::Stale(format!("stale_rev: {detail}"))
        } else {
            Answer::Refused(format!("{code}: {detail}"))
        })
    };
    let outcome = v
        .get("remediated")
        .and_then(|r| r.get("outcome"))
        .or(v.get("outcome"));
    if let Some(a) = refusal(
        v.get("dry_run")
            .and_then(|d| d.get("response"))
            .and_then(|r| r.get("Rejected")),
    )
    .or_else(|| refusal(outcome.and_then(|o| o.get("Refused"))))
    {
        return a;
    }
    // `recorded` is the answer to a retry: done only when BBP's log confirms the
    // send applied (`settled.applied`); `settled: "unknown"` is not a success.
    if let Some(r) = v.get("recorded") {
        let applied = r.get("settled").and_then(|s| s.get("applied")).is_some();
        return match (req.dry_run, applied) {
            (false, true) => Answer::Done,
            _ => unsure(req, "the decision is not confirmed applied"),
        };
    }
    let done = outcome.and_then(Value::as_str) == Some("Done");
    match (req.dry_run, v.get("dry_run").is_some(), done) {
        (true, true, _) => Answer::Previewed,
        (false, _, true) => Answer::Done,
        _ => unsure(req, "the reply had an unknown shape"),
    }
}

/// A confirm button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Button {
    /// Only dismisses.
    Cancel,
    /// Drops the claim.
    Reject,
    /// Primary: accepts the claim as shown.
    Accept,
    /// Primary of the confirm for a claim that can be undone.
    Approve,
    /// Keeps this candidate (claim id) and drops the others.
    Choose(u64),
}

/// The D58 confirm for an irreversible claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Confirm {
    /// "Approve the {claim} claim?"
    pub title: String,
    /// What approving does and does not do; never mentions running anything.
    pub body: &'static str,
    /// Left to right; the first one has focus.
    pub buttons: [Button; 3],
}

impl Confirm {
    /// The confirm for Approve on `row`; `None` when the claim can be undone
    /// (those approve directly).
    pub(crate) fn approve(row: &Row) -> Option<Self> {
        if row.reversible != Some(false) {
            return None;
        }
        let claim = row.claim.as_ref().map_or("this", |c| c.text.as_str());
        Some(Self {
            title: format!("Approve the {claim} claim?"),
            body: "Approving accepts the claim as shown. It adds no budget and does not run the action.",
            buttons: [Button::Cancel, Button::Reject, Button::Accept],
        })
    }

    #[cfg_attr(not(test), expect(dead_code))] // kept for the view (#1416); the popover has the text
    /// The button that has focus first: always Cancel (D58).
    pub(crate) fn focus(&self) -> Button {
        self.buttons[0]
    }
}

/// A popover the tab asks the window to show: the D58 confirm, and the same
/// shape for a reversible Approve and a Choose (card #1869). The first
/// button cancels and has focus; `lead` is the primary one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Panel {
    pub title: String,
    pub body: &'static str,
    /// Left to right, each with its label.
    pub buttons: Vec<(Button, String)>,
    pub lead: usize,
}

const ACCEPTS: &str =
    "Approving accepts the claim as shown. It adds no budget and does not run the action.";

impl Panel {
    /// The D58 confirm of an irreversible claim, as a panel.
    pub(crate) fn of(c: &Confirm) -> Self {
        let label = |b: &Button| match b {
            Button::Cancel => "Cancel",
            Button::Reject => "Reject",
            Button::Accept => "Accept claim",
            Button::Approve => "Approve",
            Button::Choose(_) => "Choose",
        };
        let buttons: Vec<_> = c
            .buttons
            .iter()
            .map(|b| (*b, label(b).to_owned()))
            .collect();
        let lead = buttons
            .iter()
            .position(|(b, _)| *b == Button::Accept)
            .unwrap_or(1);
        Self {
            title: c.title.clone(),
            body: c.body,
            buttons,
            lead,
        }
    }

    /// The same confirm for a claim that can be undone: no irreversibility wording.
    pub(crate) fn reversible(row: &Row) -> Self {
        let claim = row.claim.as_ref().map_or("this", |c| c.text.as_str());
        Self {
            title: format!("Approve the {claim} claim?"),
            body: ACCEPTS,
            buttons: vec![
                (Button::Cancel, "Cancel".to_owned()),
                (Button::Reject, "Reject".to_owned()),
                (Button::Approve, "Approve".to_owned()),
            ],
            lead: 2,
        }
    }

    /// Which candidate to keep: Cancel first, then one button per candidate, then Reject.
    pub(crate) fn choice(row: &Row) -> Self {
        let mut buttons = vec![(Button::Cancel, "Cancel".to_owned())];
        buttons.extend(
            row.candidates
                .iter()
                .map(|c| (Button::Choose(c.id), format!("Choose {}", c.text))),
        );
        buttons.push((Button::Reject, "Reject".to_owned()));
        Self {
            title: "Two candidates are about equally good".to_owned(),
            body: "Pick the one to keep. The others are dropped and nothing runs.",
            buttons,
            lead: 1,
        }
    }

    /// The confirm of a previewed Choose.
    pub(crate) fn chosen(row: &Row, id: u64) -> Self {
        let text = row
            .candidates
            .iter()
            .find(|c| c.id == id)
            .map_or("this", |c| c.text.as_str());
        Self {
            title: format!("Keep {text}?"),
            body: "Choosing keeps this claim and drops the others. It does not run anything.",
            buttons: vec![
                (Button::Cancel, "Cancel".to_owned()),
                (Button::Choose(id), "Keep it".to_owned()),
            ],
            lead: 1,
        }
    }
}

/// "Try both builds": the candidates side by side. Pure display; launching
/// anything is not part of v0 (Q43).
#[cfg_attr(not(test), expect(dead_code))] // kept for the view (#1416); the popover has the text
pub(crate) fn side_by_side(row: &Row) -> Vec<&Claim> {
    row.candidates.iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lel::parse;

    const FIXTURE: &str = include_str!("testdata/lel_inbox.json");

    fn rows() -> Vec<Row> {
        parse(FIXTURE).unwrap()
    }

    #[test]
    fn preview_comes_first_and_carries_the_displayed_rev() {
        let r = &rows()[0];
        let p = Request::preview(r, Act::Approve).unwrap();
        assert!(p.is_dry_run());
        let v = rusty_json::Value::parse(&p.args()).unwrap();
        assert_eq!(v.get("id").and_then(|x| x.as_str()), Some("T1/msg:12/3"));
        assert_eq!(v.get("rev").and_then(|x| x.as_u64()), Some(41));
        assert_eq!(v.get("action").and_then(|x| x.as_str()), Some("approve"));
        assert_eq!(v.get("dry_run").and_then(|x| x.as_bool()), Some(true));
        let a = p.apply();
        assert!(!a.is_dry_run());
        assert!(a.args().contains("\"rev\":41") && a.args().contains("\"dry_run\":false"));
    }

    #[test]
    fn choose_must_name_a_candidate() {
        let rows = rows();
        let ok = Request::preview(&rows[1], Act::Choose(21)).unwrap();
        assert!(ok.args().contains("\"chosen\":21"));
        assert_eq!(
            Request::preview(&rows[1], Act::Choose(99)),
            Err(Refusal::NotACandidate(99))
        );
        assert_eq!(
            Request::preview(&rows[0], Act::Choose(21)),
            Err(Refusal::NothingToChoose)
        );
        assert_eq!(
            Request::preview(&rows[1], Act::Approve),
            Err(Refusal::ChooseInstead)
        );
    }

    #[test]
    fn a_task_stop_needs_a_reason_to_reject() {
        let rows = rows();
        assert_eq!(
            Request::preview(&rows[2], Act::Reject(None)),
            Err(Refusal::NeedsReason)
        );
        assert_eq!(
            Request::preview(&rows[2], Act::Reject(Some("  ".into()))),
            Err(Refusal::NeedsReason)
        );
        let p = Request::preview(&rows[2], Act::Reject(Some("out of scope \"x\"".into()))).unwrap();
        let v = rusty_json::Value::parse(&p.args()).unwrap();
        assert_eq!(
            v.get("reason").and_then(|x| x.as_str()),
            Some("out of scope \"x\"")
        );
        // A claim reject sends no reason.
        let c = Request::preview(&rows[0], Act::Reject(Some("x".into()))).unwrap();
        assert!(!c.args().contains("reason"));
    }

    const DRY: &str = r#"{"dry_run":{"step":{"verb":"claim","args":[]},"response":{"Accepted":"Ok"},"events":[],"then":[]}}"#;
    const DRY_STALE: &str = r#"{"dry_run":{"step":{"verb":"claim","args":[]},"response":{"Rejected":{"code":"StaleRev","detail":"human view changed"}},"events":[],"then":[]}}"#;
    const DONE: &str = r#"{"outcome":"Done"}"#;
    const REFUSED: &str =
        r#"{"outcome":{"Refused":{"step":1,"code":"DepClosed","detail":"a dependency closed"}}}"#;
    const STALE: &str =
        r#"{"outcome":{"Refused":{"step":0,"code":"StaleRev","detail":"human view changed"}}}"#;

    #[test]
    fn a_stale_rev_is_shown_not_retried() {
        let r = &rows()[0];
        let p = Request::preview(r, Act::Approve).unwrap();
        assert_eq!(answer(&p, true, DRY), Answer::Previewed);
        assert_eq!(answer(&p.apply(), true, DONE), Answer::Done);
        let msg = "stale_rev: T1/msg:12/3 is at rev 42, not 41; re-read the inbox";
        assert_eq!(answer(&p.apply(), false, msg), Answer::Stale(msg.into()));
        assert_eq!(
            answer(&p, false, "closed"),
            Answer::Refused("closed".into())
        );
    }

    #[test]
    fn the_clients_real_stale_text_is_stale() {
        let p = Request::preview(&rows()[0], Act::Approve).unwrap();
        let text = "inbox_act: HTTP 409: stale_rev: T1/msg:12/3 is at rev 42, not 41";
        assert_eq!(answer(&p.apply(), false, text), Answer::Stale(text.into()));
        assert_eq!(answer(&p, false, text), Answer::Stale(text.into()));
    }

    #[test]
    fn a_failed_real_send_is_unknown_unless_the_board_refused_it() {
        let p = Request::preview(&rows()[0], Act::Approve).unwrap();
        for why in [
            "The board did not answer in time",
            "inbox_act: HTTP 502: bad gateway",
        ] {
            assert!(
                matches!(answer(&p.apply(), false, why), Answer::Unknown(_)),
                "{why}"
            );
            // A dry run wrote nothing, so it is only refused.
            assert!(
                matches!(answer(&p, false, why), Answer::Refused(_)),
                "{why}"
            );
        }
        let no = "inbox_act: HTTP 403: requires capability approve";
        assert!(matches!(answer(&p.apply(), false, no), Answer::Refused(_)));
    }

    #[test]
    fn a_host_refusal_inside_a_successful_call_is_not_success() {
        let r = &rows()[0];
        let p = Request::preview(r, Act::Approve).unwrap();
        assert!(matches!(answer(&p, true, DRY_STALE), Answer::Stale(_)));
        assert!(matches!(answer(&p.apply(), true, STALE), Answer::Stale(_)));
        assert_eq!(
            answer(&p.apply(), true, REFUSED),
            Answer::Refused("DepClosed: a dependency closed".into())
        );
        let remediated = r#"{"remediated":{"outcome":{"Refused":{"step":0,"code":"StaleRev","detail":"x"}},"card":{}}}"#;
        assert!(matches!(
            answer(&p.apply(), true, remediated),
            Answer::Stale(_)
        ));
        let applied = r#"{"remediated":{"outcome":"Done","card":{}}}"#;
        assert_eq!(answer(&p.apply(), true, applied), Answer::Done);
        let settled = r#"{"recorded":{"card":{},"settled":{"applied":{"rev":9}}}}"#;
        assert_eq!(answer(&p.apply(), true, settled), Answer::Done);
        let unknown = r#"{"recorded":{"card":{},"settled":"unknown"}}"#;
        assert!(matches!(
            answer(&p.apply(), true, unknown),
            Answer::Unknown(_)
        ));
    }

    #[test]
    fn an_unreadable_or_unknown_reply_is_never_success() {
        let r = &rows()[0];
        let p = Request::preview(r, Act::Approve).unwrap();
        for body in ["{}", "not json", r#"{"outcome":"#, r#"{"outcome":"Maybe"}"#] {
            // A real send may have committed: unknown, so the tab re-reads.
            assert!(
                matches!(answer(&p.apply(), true, body), Answer::Unknown(_)),
                "{body}"
            );
            // A dry run wrote nothing: refused.
            assert!(
                matches!(answer(&p, true, body), Answer::Refused(_)),
                "{body}"
            );
        }
        // A preview never reads as done, and a real send never as a preview.
        assert!(matches!(answer(&p, true, DONE), Answer::Refused(_)));
        assert!(matches!(answer(&p.apply(), true, DRY), Answer::Unknown(_)));
        // An explicit refusal stays a refusal.
        assert!(matches!(
            answer(&p.apply(), true, REFUSED),
            Answer::Refused(_)
        ));
    }

    #[test]
    fn irreversible_approve_confirms_with_cancel_first() {
        let rows = rows();
        let c = Confirm::approve(&rows[0]).unwrap();
        assert_eq!(c.title, "Approve the Drop the legacy export table claim?");
        assert_eq!(c.focus(), Button::Cancel);
        assert_eq!(c.buttons, [Button::Cancel, Button::Reject, Button::Accept]);
        let words = c.body.to_lowercase();
        assert!(words.contains("does not run the action"));
        assert!(!words.contains("move") && !words.contains("execut"));
        assert!(Confirm::approve(&rows[1]).is_none());
    }

    #[test]
    fn both_builds_are_just_the_candidates() {
        let rows = rows();
        let ids: Vec<u64> = side_by_side(&rows[1]).iter().map(|c| c.id).collect();
        assert_eq!(ids, [21, 22]);
        assert!(side_by_side(&rows[0]).is_empty());
    }
}
