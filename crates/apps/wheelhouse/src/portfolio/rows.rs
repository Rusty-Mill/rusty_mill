//! What the tab says for a [`View`], as plain rows: the words, not the pixels
//! (see `paint`). Every state has its own words; wording for findings comes
//! from [`headline`], so candidates stay candidates.

use super::{Basis, Finding, FindingKind, Snapshot, View, headline};

/// How a row is drawn; the label is in the words, so colour is never alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    /// A banner: partial, truncated, hidden, stale, failed.
    Notice,
    /// The last good snapshot shown after a failure.
    Dimmed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub title: String,
    pub detail: String,
    pub tone: Tone,
}

fn row(title: impl Into<String>, detail: impl Into<String>, tone: Tone) -> Row {
    Row {
        title: title.into(),
        detail: detail.into(),
        tone,
    }
}

/// The rows for `view` at `now` (seconds, the clock of `as_of`).
pub fn rows(view: &View, now: u64) -> Vec<Row> {
    match view {
        View::Unconfigured { missing } => vec![row(
            "Portfolio Intelligence is not set up",
            format!("Set [portfolio] {missing} in the Wheelhouse config."),
            Tone::Notice,
        )],
        View::Loading => vec![row("Reading Portfolio Intelligence", "", Tone::Plain)],
        View::Empty { as_of } => vec![row(
            "Nothing to show in this view",
            format!(
                "Read {}. Hidden or unavailable items are not counted.",
                ago(*as_of, now)
            ),
            Tone::Plain,
        )],
        View::Failed { reason, last } => {
            let mut out = vec![row(
                "Could not read Portfolio Intelligence",
                reason.clone(),
                Tone::Notice,
            )];
            if let Some(s) = last {
                out.push(row(
                    format!("Last good read, {}", ago(s.as_of, now)),
                    "",
                    Tone::Dimmed,
                ));
                out.extend(snapshot(s, now, Tone::Dimmed));
            }
            out
        }
        View::Ready(s) => snapshot(s, now, Tone::Plain),
    }
}

fn snapshot(s: &Snapshot, now: u64, tone: Tone) -> Vec<Row> {
    let mut out = vec![row(
        format!("{} projects and repositories", s.entities.len()),
        format!("Read {}. Scope size: not reported.", ago(s.as_of, now)),
        tone,
    )];
    if s.is_stale(now) {
        out.push(row(
            "This read is stale",
            "Reopen the tab to read again.",
            Tone::Notice,
        ));
    }
    if s.partial {
        out.push(row(
            "Partial",
            "Portfolio Intelligence says this answer is incomplete.",
            Tone::Notice,
        ));
    }
    if s.truncated {
        out.push(row(
            "More than one page",
            "Only the first page of each list is shown.",
            Tone::Notice,
        ));
    }
    if s.hidden > 0 {
        out.push(row(
            format!("{} hidden: incomplete", s.hidden),
            "Left out because evidence or Portfolio Intelligence's advisory mark is missing.",
            Tone::Notice,
        ));
    }
    for (kind, name, note) in SECTIONS {
        let group: Vec<_> = s.findings.iter().filter(|f| f.kind == kind).collect();
        if group.is_empty() {
            continue;
        }
        out.push(row(format!("{name} ({})", group.len()), note, tone));
        out.extend(group.into_iter().map(|f| finding(f, tone)));
    }
    out
}

/// The finding lists, in the order shown, with what each one does and does not say.
const SECTIONS: [(FindingKind, &str, &str); 5] = [
    (
        FindingKind::Dormancy,
        "Dormancy",
        "Observed inactivity for a window, not abandonment.",
    ),
    (
        FindingKind::Activity,
        "Activity",
        "What Portfolio Intelligence observed or inferred.",
    ),
    (
        FindingKind::Duplicate,
        "Duplicate candidates",
        "Similar, not verified as duplicates. The owner decides.",
    ),
    (
        FindingKind::Consolidation,
        "Consolidation candidates",
        "Suggestions only. The owner decides.",
    ),
    (
        FindingKind::Link,
        "Name matches",
        "Unverified: the names match, nothing more is known.",
    ),
];

fn finding(f: &Finding, tone: Tone) -> Row {
    let basis = match f.basis {
        Some(Basis::Observed) => "observed",
        Some(Basis::Inferred) => "inferred",
        None => "candidate",
    };
    let decide = match f.kind {
        FindingKind::Activity => "advisory",
        _ => "advisory, the owner decides",
    };
    let detail = format!("{basis} · {decide} · {} evidence", f.evidence.len());
    row(headline(f), detail, tone)
}

/// "just now", "N min ago", "N h ago" or "N d ago".
pub fn ago(then: u64, now: u64) -> String {
    let s = now.saturating_sub(then);
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86399 => format!("{} h ago", s / 3600),
        _ => format!("{} d ago", s / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::portfolio::{Entity, EntityKind};

    fn finding(kind: FindingKind) -> Finding {
        Finding {
            kind,
            subject: "alpha".into(),
            repositories: vec![],
            evidence: vec!["e".into(), "f".into()],
            basis: None,
            hedged: true,
            since: None,
            window_days: None,
        }
    }

    fn snap() -> Snapshot {
        Snapshot {
            as_of: 100,
            entities: vec![Entity {
                id: "p".into(),
                kind: EntityKind::Project,
                label: "P".into(),
            }],
            findings: vec![finding(FindingKind::Duplicate)],
            hidden: 0,
            partial: false,
            truncated: false,
            grant_size: None,
        }
    }

    #[test]
    fn unconfigured_names_the_missing_key() {
        let r = rows(
            &View::Unconfigured {
                missing: "cli".into(),
            },
            0,
        );
        assert!(r[0].detail.contains("[portfolio] cli"));
    }

    #[test]
    fn a_finding_row_keeps_its_hedges_and_evidence_count() {
        let r = rows(&View::Ready(snap()), 120);
        let f = r.last().unwrap();
        assert_eq!(r[r.len() - 2].title, "Duplicate candidates (1)");
        assert_eq!(f.title, "Duplicate candidate: alpha");
        assert_eq!(
            f.detail,
            "candidate · advisory, the owner decides · 2 evidence"
        );
        assert!(r[0].detail.contains("Scope size: not reported"));
    }

    #[test]
    fn notices_for_partial_truncated_hidden_and_stale() {
        let mut s = snap();
        (s.partial, s.truncated, s.hidden) = (true, true, 3);
        let titles: Vec<_> = rows(&View::Ready(s), 100 + 301)
            .into_iter()
            .map(|r| r.title)
            .collect();
        assert!(titles.iter().any(|t| t == "This read is stale"));
        assert!(titles.iter().any(|t| t == "Partial"));
        assert!(titles.iter().any(|t| t == "More than one page"));
        assert!(titles.iter().any(|t| t == "3 hidden: incomplete"));
    }

    #[test]
    fn failure_shows_the_reason_and_the_last_read_dimmed() {
        let v = View::Failed {
            reason: "down".into(),
            last: Some(Box::new(snap())),
        };
        let r = rows(&v, 100);
        assert_eq!((r[0].detail.as_str(), r[0].tone), ("down", Tone::Notice));
        assert!(r[1].title.starts_with("Last good read"));
        assert!(r[2..].iter().all(|x| x.tone == Tone::Dimmed));
    }

    #[test]
    fn findings_group_by_kind_in_a_fixed_order_and_empty_groups_are_left_out() {
        let mut s = snap();
        s.findings = vec![
            finding(FindingKind::Duplicate),
            finding(FindingKind::Dormancy),
            finding(FindingKind::Dormancy),
            finding(FindingKind::Activity),
        ];
        let heads: Vec<_> = rows(&View::Ready(s), 100)
            .into_iter()
            .map(|r| r.title)
            .filter(|t| t.ends_with(')') && !t.contains(':'))
            .collect();
        assert_eq!(
            heads,
            ["Dormancy (2)", "Activity (1)", "Duplicate candidates (1)"]
        );
    }

    #[test]
    fn dormancy_says_observed_inactivity_never_abandonment() {
        let mut s = snap();
        s.findings = vec![finding(FindingKind::Dormancy)];
        let r = rows(&View::Ready(s), 100);
        let head = r.iter().find(|x| x.title.starts_with("Dormancy")).unwrap();
        assert!(head.detail.contains("not abandonment"));
        let all: String = r.iter().map(|x| x.title.clone() + &x.detail).collect();
        assert!(!all.to_lowercase().contains("abandoned"));
    }

    #[test]
    fn ago_steps() {
        assert_eq!(ago(10, 20), "just now");
        assert_eq!(ago(0, 120), "2 min ago");
        assert_eq!(ago(0, 7200), "2 h ago");
        assert_eq!(ago(0, 172800), "2 d ago");
        assert_eq!(ago(50, 10), "just now");
    }
}
