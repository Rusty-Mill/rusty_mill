//! What the tab says for a [`View`], as plain rows: the words, not the pixels
//! (see `paint`). Every state has its own words; wording for findings comes
//! from [`headline`], so candidates stay candidates.

use super::{Basis, Finding, FindingKind, Snapshot, View, headline};

/// How a row is drawn; the label is in the words, so colour is never alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    /// A banner: partial, truncated, stale, failed.
    Notice,
    /// The last good snapshot shown after a failure.
    Dimmed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub title: String,
    pub detail: String,
    pub tone: Tone,
    /// Which finding this row is, counted in the order shown; `None` for notices and headings.
    pub item: Option<usize>,
    /// The row the selection is on (set by the tab, never by `rows`).
    pub picked: bool,
}

fn row(title: impl Into<String>, detail: impl Into<String>, tone: Tone) -> Row {
    Row {
        title: title.into(),
        detail: detail.into(),
        tone,
        item: None,
        picked: false,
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
    let mut n = 0;
    for (kind, name, note) in SECTIONS {
        let group: Vec<_> = s.findings.iter().filter(|f| f.kind == kind).collect();
        if group.is_empty() {
            continue;
        }
        out.push(row(format!("{name} ({})", group.len()), note, tone));
        for f in group {
            out.push(Row {
                item: Some(n),
                ..finding(f, tone)
            });
            n += 1;
        }
    }
    out
}

/// The findings in the order the list shows them: grouped by kind.
fn ordered(s: &Snapshot) -> Vec<&Finding> {
    SECTIONS
        .iter()
        .flat_map(|(kind, ..)| s.findings.iter().filter(move |f| f.kind == *kind))
        .collect()
}

/// The snapshot a view shows, fresh or the last good one after a failure.
fn shown(view: &View) -> Option<&Snapshot> {
    match view {
        View::Ready(s) => Some(s),
        View::Failed { last, .. } => last.as_deref(),
        _ => None,
    }
}

/// How many findings the list holds (what Up and Down can select).
pub fn items(view: &View) -> usize {
    shown(view).map_or(0, |s| s.findings.len())
}

/// Everything Portfolio Intelligence said about finding `n`, as rows; empty if there is none.
/// Evidence shows the entity's name when the registry listed it, else its id.
pub fn detail(view: &View, n: usize) -> Vec<Row> {
    let Some(s) = shown(view) else {
        return vec![];
    };
    let tone = if matches!(view, View::Failed { .. }) {
        Tone::Dimmed
    } else {
        Tone::Plain
    };
    let Some(f) = ordered(s).get(n).copied() else {
        return vec![];
    };
    let entries = |out: &mut Vec<Row>, head: &str, ids: &[String]| {
        out.push(row(format!("{head} ({})", ids.len()), "", tone));
        for id in ids {
            // One row each, so a long list scrolls instead of being cut off.
            let label = s.entities.iter().find(|e| &e.id == id).map(|e| &e.label);
            match label {
                Some(l) => out.push(row(l.clone(), id.clone(), tone)),
                None => out.push(row(id.clone(), "", tone)),
            }
        }
    };
    // The qualification leads the first visible row, ahead of any long evidence list.
    let back = "Press Enter to go back to the list.";
    let lead = match incomplete(f) {
        Some(why) => format!("{} · {back}", flag(why)),
        None => back.to_owned(),
    };
    let mut out = vec![row(headline(f), lead, tone)];
    entries(&mut out, "Repositories", &f.repositories);
    entries(&mut out, "Evidence", &f.evidence);
    if let (Some(since), Some(days)) = (&f.since, f.window_days) {
        out.push(row(
            "Last observed work",
            format!("{since}, over a {days}-day window. Observed inactivity, not abandonment."),
            tone,
        ));
    }
    out.push(finding(f, tone));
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
    let detail = match incomplete(f) {
        Some(why) => format!("{} · {detail}", flag(why)),
        None => detail,
    };
    row(headline(f), detail, tone)
}

fn flag(why: &str) -> String {
    format!("NOT AN EVIDENCED INSIGHT ({why})")
}

/// D1061: a finding lacking evidence or PI's hedge is shown, flagged, never dropped.
fn incomplete(f: &Finding) -> Option<&'static str> {
    match (f.evidence.is_empty(), f.hedged) {
        (true, true) => Some("no evidence"),
        (true, false) => Some("no evidence, not marked advisory"),
        (false, false) => Some("not marked advisory"),
        (false, true) => None,
    }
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
    fn notices_for_partial_truncated_and_stale() {
        let mut s = snap();
        (s.partial, s.truncated) = (true, true);
        let titles: Vec<_> = rows(&View::Ready(s), 100 + 301)
            .into_iter()
            .map(|r| r.title)
            .collect();
        assert!(titles.iter().any(|t| t == "This read is stale"));
        assert!(titles.iter().any(|t| t == "Partial"));
        assert!(titles.iter().any(|t| t == "More than one page"));
    }

    #[test]
    fn an_incomplete_finding_carries_a_text_flag_and_a_complete_one_does_not() {
        let mut none = finding(FindingKind::Duplicate);
        none.evidence.clear();
        let mut unhedged = finding(FindingKind::Link);
        unhedged.hedged = false;
        let mut both = finding(FindingKind::Activity);
        (both.evidence, both.hedged) = (vec![], false);
        let mut s = snap();
        s.findings = vec![none, unhedged, both, finding(FindingKind::Dormancy)];
        let flagged: Vec<_> = rows(&View::Ready(s), 100)
            .into_iter()
            .filter(|r| r.item.is_some())
            .map(|r| r.detail.starts_with("NOT AN EVIDENCED INSIGHT"))
            .collect();
        assert_eq!(flagged, [false, true, true, true]);
    }

    #[test]
    fn an_opened_incomplete_finding_leads_with_the_flag_before_a_long_evidence_list() {
        let mut f = finding(FindingKind::Duplicate);
        f.hedged = false;
        f.evidence = (0..50).map(|i| format!("e{i}")).collect();
        let mut s = snap();
        s.findings = vec![f, finding(FindingKind::Link)];
        let v = View::Ready(s);
        let d = detail(&v, 0);
        assert!(d.len() > 50);
        assert!(
            d[0].detail
                .starts_with("NOT AN EVIDENCED INSIGHT (not marked advisory)")
        );
        assert!(!detail(&v, 1)[0].detail.contains("NOT AN EVIDENCED"));
        // Last-good view after a failure keeps the flag, dimmed.
        let failed = View::Failed {
            reason: "down".into(),
            last: Some(Box::new(match v {
                View::Ready(s) => s,
                _ => unreachable!(),
            })),
        };
        let d = detail(&failed, 0);
        assert!(d[0].detail.starts_with("NOT AN EVIDENCED INSIGHT"));
        assert_eq!(d[0].tone, Tone::Dimmed);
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
    fn items_are_numbered_in_the_order_shown_and_detail_follows_that_order() {
        let mut s = snap();
        let mut d = finding(FindingKind::Dormancy);
        (d.subject, d.since, d.window_days) = ("beta".into(), Some("2026-01-01".into()), Some(90));
        d.repositories = vec!["p".into()];
        s.findings = vec![finding(FindingKind::Duplicate), d];
        let v = View::Ready(s);
        let nums: Vec<_> = rows(&v, 100).iter().filter_map(|r| r.item).collect();
        assert_eq!(nums, [0, 1]);
        assert_eq!(items(&v), 2);
        let first = detail(&v, 0);
        assert!(first[0].title.starts_with("No activity since 2026-01-01"));
        assert_eq!(first[1].title, "Repositories (1)");
        assert_eq!(
            first[2].title, "P",
            "a known entity shows its name, then its id"
        );
        assert_eq!(first[2].detail, "p");
        assert!(first.iter().any(|r| r.detail.contains("not abandonment")));
        assert!(detail(&v, 1)[0].title.starts_with("Duplicate candidate"));
        assert!(detail(&v, 2).is_empty());
        assert!(detail(&View::Loading, 0).is_empty());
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
