//! The reconciler (card #1783): where the board and its owners disagree, in plain words.
//!
//! Pure. It reads what [`crate::refs::view`] and the merge watch already found and lists, per
//! open card: a merged pull request while the card is open, a superseded decision it cites, a
//! document pinned at an old revision, a pointer that no longer resolves. It writes nothing; a
//! caller may post [`Finding`]s as one comment per card, and [`comment_text`] carries a
//! fingerprint so an unchanged set is never posted twice. It never closes a card: only a
//! standalone `Closes card #N` marker or a person does (ADR-0008).

use serde::Serialize;
use uuid::Uuid;

use crate::domain::{Card, Column, text_hash};
use crate::mergewatch::{MergedOpen, Why};
use crate::refs::{RefView, Relation, Status};

/// Starts every comment this module writes; the fingerprint closes it.
pub const PREFIX: &str = "Reconciler: ";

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
    /// What a persistent comment says instead, when `text` holds facts the card does not already
    /// carry (a merged pull request found by marker or mention): a comment outlives the card's
    /// project and repository links, so it must hold nothing a later reader was not cleared for.
    #[serde(skip)]
    pub stored: Option<String>,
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
        stored: None,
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
            let mut f = at(Kind::MergedOpen, p.url.clone(), text);
            if p.why != Why::Evidence {
                // Evidence is already on the card; a marker or mention was found in the
                // repository, so the comment names no URL or merge fact.
                f.stored = Some(
                    "a merged pull request points at this card but is not listed on it: ask board_reconcile which, and whether it finishes the work."
                        .to_owned(),
                );
            }
            f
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

/// A short code for a set of findings: the same set always gives the same code.
#[must_use]
pub fn fingerprint(found: &[Finding]) -> String {
    // Kind, subject and the finding's own words: they carry the observed version, state and
    // status category, so a changed observation is a changed set. Sorted, so order is moot.
    let mut keys: Vec<String> = found
        .iter()
        .map(|f| format!("{:?}|{}|{}", f.kind, f.subject, f.text))
        .collect();
    keys.sort();
    format!("{:08x}", text_hash(&keys.join("\n"), "") & 0xffff_ffff)
}

/// The one comment for a card's findings, ending in their fingerprint. Lines that would pass
/// the comment limit are replaced by a count.
#[must_use]
pub fn comment_text(found: &[Finding]) -> String {
    let budget = crate::domain::MAX_COMMENT_BYTES - 40;
    let mut text = format!("{PREFIX}{} disagreement(s) with the owners:", found.len());
    for (i, f) in found.iter().enumerate() {
        let said = f.stored.as_deref().unwrap_or(&f.text);
        if text.len() + said.len() + 3 > budget {
            text.push_str(&format!("\n- ...and {} more", found.len() - i));
            break;
        }
        text.push_str("\n- ");
        text.push_str(said);
    }
    text.push_str(&format!("\n[fp:{}]", fingerprint(found)));
    text
}

/// Whether the card's latest reconciler comment already says exactly these findings.
#[must_use]
pub fn already_said(card: &Card, found: &[Finding]) -> bool {
    let tail = format!("[fp:{}]", fingerprint(found));
    card.comments
        .iter()
        .rev()
        .find(|c| c.text.starts_with(PREFIX))
        .is_some_and(|c| c.text.ends_with(&tail))
}

/// Whether `current` (the card as the commit sees it) should get a comment for findings made
/// while it was in `observed_project`: not if it has since moved to another project, whose
/// readers the evidence was never checked for, and not if it already says exactly this.
#[must_use]
pub fn should_post(current: &Card, observed_project: &str, found: &[Finding]) -> bool {
    current.project == observed_project && !already_said(current, found)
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
    fn a_changed_observation_is_a_changed_set_and_order_is_moot() {
        let c = card();
        let pinned = |now: &str| RefView {
            stale: true,
            version: Some(now.into()),
            ..view(
                "file:o/r/a.md@A",
                Relation::Evidence,
                Status::Resolved,
                None,
            )
        };
        let fp = |refs: &[RefView]| fingerprint(&findings(&c, refs, None));
        assert_ne!(
            fp(&[pinned("B")]),
            fp(&[pinned("C")]),
            "pin A now at B vs C"
        );
        assert_eq!(fp(&[pinned("B")]), fp(&[pinned("B")]), "unchanged");
        let gone = view("Q5", Relation::Log, Status::Unknown, None);
        let down = view("Q5", Relation::Log, Status::Unreachable, None);
        assert_ne!(
            fp(std::slice::from_ref(&gone)),
            fp(std::slice::from_ref(&down)),
            "status category"
        );
        let other = view("D9", Relation::Log, Status::Unknown, None);
        assert_eq!(
            fp(&[gone.clone(), other.clone()]),
            fp(&[other, gone]),
            "order"
        );
    }

    #[test]
    fn a_stored_comment_carries_no_repository_fact_the_card_does_not_already_hold() {
        let c = card();
        for why in [Why::Marker, Why::Mention] {
            let mut m = merged(&c);
            m.prs[0].why = why;
            let found = findings(&c, &[], Some(&m));
            let comment = comment_text(&found);
            assert!(
                !comment.contains("github.com") && !comment.contains("merged with"),
                "{comment}"
            );
            assert!(
                found[0].text.contains("pull/9"),
                "the report to the caller keeps it"
            );
        }
        let mut m = merged(&c);
        m.prs[0].why = Why::Evidence;
        let comment = comment_text(&findings(&c, &[], Some(&m)));
        assert!(
            comment.contains("pull/9"),
            "already listed on the card as evidence"
        );
    }

    #[test]
    fn a_card_moved_to_another_project_since_the_findings_gets_no_comment() {
        let c = card();
        let found = findings(
            &c,
            &[view("Q5", Relation::Log, Status::Unknown, None)],
            None,
        );
        assert!(should_post(&c, "p", &found));
        assert!(
            !should_post(&c, "other", &found),
            "moved: evidence not checked for its readers"
        );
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

    #[test]
    fn the_comment_is_not_repeated_while_unchanged() {
        let mut c = card();
        let refs = [view("card:1", Relation::Related, Status::Unknown, None)];
        let found = findings(&c, &refs, None);
        assert!(!already_said(&c, &found));
        let by = crate::domain::Actor {
            name: "r".into(),
            caps: [crate::domain::Capability::Triage].into(),
            projects: None,
            provider: None,
        };
        let text = comment_text(&found);
        c = c.comment_with_state(&by, &text, None, 1).expect("comment");
        assert!(already_said(&c, &found));
        let more = findings(
            &c,
            &[
                refs[0].clone(),
                view("Q5", Relation::Log, Status::Unreachable, None),
            ],
            None,
        );
        assert!(!already_said(&c, &more), "a changed set is said again");
        assert!(text.len() < crate::domain::MAX_COMMENT_BYTES);
    }
}
