//! The reconciler (card #1783): where the board and its owners disagree, in plain words.
//!
//! Pure. It reads what [`crate::refs::view`] and the merge watch already found and lists, per
//! open card: a merged pull request while the card is open, a superseded decision it cites, a
//! document pinned at an old revision, a pointer that no longer resolves. It writes nothing,
//! and persists nothing: every finding rests on a fact resolved outside the card (a merge, a
//! log state, a document version), so it is shown only to a caller who may read it, never
//! stored on the card where a later reader might not. It never closes a card: only a
//! standalone `Closes card #N` marker or a person does (ADR-0008).

use serde::Serialize;
use uuid::Uuid;

use crate::domain::{Card, Column};
use crate::mergewatch::{MergedOpen, Why};
use crate::refs::{RefView, Relation, Status};

/// What kind of disagreement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A merged pull request points at a card that is still open.
    MergedOpen,
    /// The card cites a decision that has since been replaced.
    SupersededDecision,
    /// The card pins a document at a revision that has since changed.
    StalePin,
    /// The card points at something that cannot be found or reached.
    UnresolvedRef,
}

/// One disagreement on one open card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// The card.
    pub card: Uuid,
    /// Its number, if assigned.
    pub number: Option<u64>,
    /// Its project.
    pub project: String,
    /// Its title.
    pub title: String,
    /// What kind.
    pub kind: Kind,
    /// The ref or link involved.
    pub subject: String,
    /// The disagreement in plain words, for the caller who asked: scoped to what they may read.
    pub text: String,
}

/// The disagreements on `card`, which must be open. `merged` is the merge watch's match for it.
#[must_use]
pub fn findings(card: &Card, refs: &[RefView], merged: Option<&MergedOpen>) -> Vec<Finding> {
    if card.column == Column::DONE || card.archived_ms.is_some() {
        return Vec::new();
    }
    let at = |kind, subject: String, text: String| Finding {
        card: card.id,
        number: card.number,
        project: card.project.clone(),
        title: card.title.clone(),
        kind,
        subject,
        text,
    };
    let mut out: Vec<Finding> = merged
        .into_iter()
        .flat_map(|m| m.prs.iter())
        .map(|p| {
            // The merge watch's own distinction: only a marker is a completion claim.
            let text = match p.why {
                Why::Marker => format!(
                    "{} merged with a `Closes card #N` marker and this card is still open in {}. It is a close candidate only: the merge watch closes it when auto-close is on and its holds, gates and child checks allow; a close by hand needs a person's own authorization.",
                    p.url, card.column
                ),
                Why::Evidence => format!(
                    "{} merged and is listed as evidence on this card, still open in {}. Evidence alone does not close a card: check whether the work is finished.",
                    p.url, card.column
                ),
                Why::Mention => format!(
                    "{} merged and mentions this card, still open in {}. A mention is not a completion claim: it may only be related.",
                    p.url, card.column
                ),
            };
            at(Kind::MergedOpen, p.url.clone(), text)
        })
        .collect();
    for r in refs {
        let subject = r.reference.clone();
        if r.relation == Relation::Log && r.state.as_deref() == Some("superseded") {
            out.push(at(
                Kind::SupersededDecision,
                subject.clone(),
                format!("cites {subject}, which has been superseded: read what replaced it."),
            ));
        }
        if r.stale {
            let now = r.version.as_deref().unwrap_or("a newer version");
            out.push(at(
                Kind::StalePin,
                subject.clone(),
                format!("pins {subject}, but the document is now at {now}: check what changed."),
            ));
        }
        if !matches!(r.status, Status::Resolved | Status::Listed) && !r.stale {
            let why = if r.status == Status::Unreachable {
                "its owner could not be reached"
            } else {
                "it cannot be found, or you may not read it"
            };
            out.push(at(
                Kind::UnresolvedRef,
                subject.clone(),
                format!("points at {subject}, but {why}."),
            ));
        }
    }
    out.sort_by(|a, b| (a.kind, &a.subject).cmp(&(b.kind, &b.subject)));
    out
}

/// Findings grouped as a plain-words report for a person.
#[must_use]
pub fn report(found: &[Finding]) -> String {
    if found.is_empty() {
        return "No disagreements found.".to_owned();
    }
    let mut out = String::new();
    for f in found {
        let n = f.number.map_or(String::new(), |n| format!("#{n} "));
        out.push_str(&format!("- Card {n}{}: {}\n", f.title, f.text));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mergewatch::{PrLink, Why};

    fn card() -> Card {
        let mut c = Card::new("Fix it", "", vec![], 0).expect("valid");
        c.number = Some(7);
        c.project = "p".into();
        c
    }

    fn view(reference: &str, relation: Relation, status: Status, state: Option<&str>) -> RefView {
        RefView {
            reference: reference.into(),
            relation,
            status,
            state: state.map(str::to_owned),
            url: None,
            version: None,
            stale: false,
        }
    }

    fn merged(c: &Card) -> MergedOpen {
        MergedOpen {
            id: c.id,
            number: c.number,
            project: c.project.clone(),
            title: c.title.clone(),
            column: c.column.clone(),
            why: Why::Marker,
            prs: vec![PrLink {
                repo: "o/r".into(),
                url: "https://github.com/o/r/pull/9".into(),
                why: Why::Marker,
            }],
        }
    }

    #[test]
    fn each_kind_is_found_in_plain_words() {
        let c = card();
        let stale = RefView {
            stale: true,
            version: Some("abc".into()),
            ..view(
                "file:o/r/a.md@old",
                Relation::Evidence,
                Status::Resolved,
                None,
            )
        };
        let refs = [
            view("D12", Relation::Log, Status::Resolved, Some("superseded")),
            stale,
            view("card:1", Relation::Related, Status::Unknown, None),
            view("Q5", Relation::Log, Status::Unreachable, None),
            view("D13", Relation::Log, Status::Resolved, Some("live")),
        ];
        let got = findings(&c, &refs, Some(&merged(&c)));
        let kinds: Vec<_> = got.iter().map(|f| f.kind).collect();
        assert_eq!(
            kinds,
            [
                Kind::MergedOpen,
                Kind::SupersededDecision,
                Kind::StalePin,
                Kind::UnresolvedRef,
                Kind::UnresolvedRef
            ]
        );
        assert!(
            got[0].text.contains(
                "pull/9 merged with a `Closes card #N` marker and this card is still open"
            )
        );
        assert!(got[1].text.contains("D12") && got[1].text.contains("superseded"));
        assert!(got[2].text.contains("abc"));
    }

    #[test]
    fn only_a_marker_reads_as_a_completion_claim() {
        let c = card();
        let say = |why| {
            let mut m = merged(&c);
            m.prs[0].why = why;
            findings(&c, &[], Some(&m))[0].text.clone()
        };
        let marker = say(Why::Marker);
        assert!(marker.contains("marker") && marker.contains("candidate only"));
        assert!(marker.contains("holds, gates") && marker.contains("person's own authorization"));
        for weak in [say(Why::Evidence), say(Why::Mention)] {
            assert!(
                !weak.contains("close it") && !weak.contains("marker"),
                "{weak}"
            );
            assert!(weak.contains("not"), "{weak}");
        }
        assert!(say(Why::Evidence).contains("Evidence alone does not close"));
    }

    #[test]
    fn evidence_that_was_not_looked_up_is_not_an_unresolved_ref() {
        let mut c = card();
        c.evidence = vec![
            "https://github.com/o/r/pull/3".into(),
            "https://example.com/proof".into(),
        ];
        let look = crate::refs::Lookup {
            card: None,
            logs: &[],
            versions: None,
        };
        let refs = crate::refs::view(&c, &look);
        assert_eq!(refs.len(), 2);
        assert!(findings(&c, &refs, None).is_empty());
    }

    #[test]
    fn a_finished_or_clean_card_has_nothing() {
        let mut c = card();
        assert!(findings(&c, &[], None).is_empty());
        c.column = Column::DONE;
        assert!(
            findings(
                &c,
                &[view("card:1", Relation::Related, Status::Unknown, None)],
                Some(&merged(&c))
            )
            .is_empty()
        );
    }
}
