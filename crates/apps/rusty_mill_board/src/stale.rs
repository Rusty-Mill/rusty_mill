//! Per-card stale notes (card #1783): a card left in work or blocked with no change for days.
//!
//! Pure, and built only from what the card itself shows: its column, claim, state line and
//! last change. Nothing resolved outside the card (a merge, a decision log, a document, another
//! project's card) enters a note, so a project move or an association change can leak nothing
//! through a comment stored on the card. Reconciler findings, which do rest on outside facts,
//! stay a scoped read ([`crate::reconcile`]).

use crate::domain::{Card, Comment};
use crate::workflow::Kind;

/// Days without a change after which a card in work or blocked is stale.
pub const STALE_DAYS: i64 = 7;

/// Every stale note starts with this, so a later run can tell it from a person's comment.
pub const PREFIX: &str = "Stale: ";

const DAY_MS: i64 = 86_400_000;

fn is_note(c: &Comment) -> bool {
    c.text.starts_with(PREFIX)
}

/// The stale note for `card` (in a column of `kind`) at `now_ms`, if it needs one: open, in
/// work or blocked, idle at least [`STALE_DAYS`], and not already carrying a note nobody has
/// answered (its newest comment is not a stale note). One note per quiet spell.
#[must_use]
pub fn note(card: &Card, kind: Option<Kind>, now_ms: i64) -> Option<String> {
    if card.archived_ms.is_some() || !matches!(kind, Some(Kind::Work | Kind::Blocked)) {
        return None;
    }
    let days = (now_ms - card.updated_ms) / DAY_MS;
    if days < STALE_DAYS || card.comments.last().is_some_and(is_note) {
        return None;
    }
    let held = card.claim.as_deref().unwrap_or("nobody");
    let state = if card.state.is_empty() {
        "not set"
    } else {
        &card.state
    };
    Some(format!(
        "{PREFIX}no change for {days} days. In {}, held by {held}; state: {state}. Update the state line, hand it off, or release the claim.",
        card.column
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 30 * DAY_MS;

    fn card(idle_days: i64) -> Card {
        let mut c = Card::new("Fix it", "", vec![], 0).expect("valid");
        c.updated_ms = NOW - idle_days * DAY_MS;
        c.claim = Some("dev".into());
        c
    }

    #[test]
    fn idle_work_card_gets_a_note_from_its_own_fields() {
        let n = note(&card(8), Some(Kind::Work), NOW).expect("stale");
        assert!(n.starts_with(PREFIX));
        assert!(n.contains("8 days") && n.contains("held by dev") && n.contains("not set"));
    }

    #[test]
    fn boundaries_and_kinds() {
        assert!(note(&card(6), Some(Kind::Work), NOW).is_none(), "not yet");
        assert!(note(&card(7), Some(Kind::Blocked), NOW).is_some());
        for k in [Kind::Backlog, Kind::Queue, Kind::Parked, Kind::Done] {
            assert!(
                note(&card(30), Some(k), NOW).is_none(),
                "{k:?} waits on purpose"
            );
        }
        assert!(note(&card(30), None, NOW).is_none(), "unknown column");
        let mut archived = card(30);
        archived.archived_ms = Some(1);
        assert!(note(&archived, Some(Kind::Work), NOW).is_none());
    }

    #[test]
    fn one_note_per_quiet_spell() {
        let mut c = card(9);
        let by = crate::domain::Actor {
            name: "bot".into(),
            caps: std::collections::BTreeSet::new(),
            projects: None,
            provider: None,
        };
        c = c
            .comment_with_state(
                &by,
                &note(&c, Some(Kind::Work), NOW).expect("first"),
                None,
                NOW - DAY_MS,
            )
            .expect("posted");
        c.updated_ms = NOW - 9 * DAY_MS;
        assert!(
            note(&c, Some(Kind::Work), NOW).is_none(),
            "unanswered: never repeated"
        );
        c = c
            .comment_with_state(&by, "on it", None, NOW - 9 * DAY_MS)
            .expect("reply");
        c.updated_ms = NOW - 9 * DAY_MS;
        assert!(
            note(&c, Some(Kind::Work), NOW).is_some(),
            "a later quiet spell gets one"
        );
    }
}
